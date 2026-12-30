//! Emoji picker (the composer, and "+" on the reaction bar): every emoji in the Apple pack, in
//! Unicode's groups and order, searchable by name, with one skin tone you pick for all. Also
//! the worker that has Windows draw emoji the pack doesn't have.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, ScrollStrategy, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window,
    base::input::{Input, InputEvent, InputState},
    div, prelude::FluentBuilder, uniform_list,
};
use ui::{Type, TypeExt, px, radius, theme};

#[derive(Default)]
struct Done {
    ready: Vec<(String, Vec<u8>)>,
    waker: Option<std::task::Waker>,
}

const SIDE: u32 = 64;

/// Start the Windows emoji worker and the task that files its results (once, at startup).
pub fn init(cx: &mut App) {
    let done: Arc<std::sync::Mutex<Done>> = Arc::default();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let d = done.clone();
    std::thread::Builder::new()
        .name("emoji".into())
        .spawn(move || {
            let Some(r) = net::emoji::Renderer::new() else { return };
            while let Ok(key) = rx.recv() {
                let px = r.render(&ui::emoji::text_of(&key), SIDE).unwrap_or_default();
                let mut d = d.lock().unwrap();
                d.ready.push((key, px));
                if let Some(w) = d.waker.take() {
                    w.wake();
                }
            }
        })
        .expect("spawn emoji thread");
    // Each missing emoji is asked for once.
    let asked = std::sync::Mutex::new(HashSet::new());
    let _ = ui::emoji::EMOJI_REQUEST.set(Box::new(move |key| {
        if asked.lock().unwrap().insert(key.clone()) {
            let _ = tx.send(key);
        }
    }));
    cx.spawn(async move |cx| loop {
        let batch = std::future::poll_fn(|c| {
            let mut d = done.lock().unwrap();
            if d.ready.is_empty() {
                d.waker = Some(c.waker().clone());
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(std::mem::take(&mut d.ready))
            }
        })
        .await;
        // Let a burst finish rendering before repainting once.
        cx.background_executor().timer(std::time::Duration::from_millis(60)).await;
        let more = std::mem::take(&mut done.lock().unwrap().ready);
        cx.update(|cx| {
            for (key, px) in batch.into_iter().chain(more) {
                if let Some(img) = (!px.is_empty()).then(|| ui::assets::bgra_to_render_image(SIDE, SIDE, px)).flatten() {
                    ui::emoji::insert(key, img, cx);
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// One emoji (by its text, any length: 👍🏽, 👩‍💻, 🇬🇪) as an image; blank for the moment it loads.
pub fn emoji_str_image(text: &str, side: f32, cx: &mut App) -> AnyElement {
    match ui::emoji::image(&ui::emoji::key_of(text), cx) {
        Some(i) => gpui_kit::img(gpui_kit::ImageSource::Render(i)).size(px(side)).into_any_element(),
        None => div().size(px(side)).into_any_element(),
    }
}

/// A single-codepoint emoji as an image.
pub fn emoji_image(e: char, side: f32, cx: &mut App) -> AnyElement {
    let mut b = [0u8; 4];
    emoji_str_image(e.encode_utf8(&mut b), side, cx)
}

/// One picker emoji: its text, Unicode name, and its five skin-tone texts if it has them.
struct Item {
    group: usize,
    text: String,
    name: &'static str,
    tones: Option<[String; 5]>,
}

/// (Unicode group, tab name).
const GROUPS: [(&str, &str); 9] = [
    ("Smileys & Emotion", "Smileys"),
    ("People & Body", "People"),
    ("Animals & Nature", "Animals"),
    ("Food & Drink", "Food"),
    ("Travel & Places", "Travel"),
    ("Activities", "Activities"),
    ("Objects", "Objects"),
    ("Symbols", "Symbols"),
    ("Flags", "Flags"),
];

fn hex_text(h: &str) -> String {
    h.split('-').filter_map(|x| u32::from_str_radix(x, 16).ok().and_then(char::from_u32)).collect()
}

/// The picker's emoji, from `assets/emoji-list.tsv` (built with the pack).
fn items() -> &'static [Item] {
    static ITEMS: std::sync::OnceLock<Vec<Item>> = std::sync::OnceLock::new();
    ITEMS.get_or_init(|| {
        include_str!("../../../../assets/emoji-list.tsv")
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                let (group, text, name, tones) = (f.next()?, f.next()?, f.next()?, f.next().unwrap_or(""));
                let group = GROUPS.iter().position(|(g, _)| *g == group)?;
                let tones: Vec<String> = tones.split(',').filter(|t| !t.is_empty()).map(hex_text).collect();
                Some(Item { group, text: hex_text(text), name, tones: <[String; 5]>::try_from(tones).ok() })
            })
            .collect()
    })
}

/// Search keywords per emoji: `chars|words` lines (every char on the line shares the words). The
/// category name is always searchable too; emoji without a line are found by category only.
const NAMES: &str = "\
😀😃😄😁|grinning smile happy face
😆😅|laugh grin sweat happy
🤣😂|joy laugh lol tears funny
😊😇|blush smile angel innocent
🙂🙃|smile upside down slight
😉😌|wink relieved calm
😍🥰😘😗😙😚|love heart eyes kiss adore
😋😛😜🤪😝|yum tongue silly crazy playful
🤑|money rich face
🤗|hug hugging
🤔🤨🧐|think thinking hmm skeptical curious
🤐🤫|zip quiet shush secret
😐😑😶|neutral blank expressionless
😏|smirk
😒🙄|unamused eye roll bored
😬|grimace awkward
🤥|lying pinocchio
😔😪😴|sad sleepy tired sleep
🤤|drool
😷🤒🤕🤢🤮🤧|sick ill mask fever hurt nausea vomit sneeze
🥵🥶|hot cold sweat freezing
🥴😵🤯|dizzy woozy mind blown
🤠|cowboy hat
🥳|party celebrate
😎🤓|cool sunglasses nerd glasses
😕😟🙁😮😯😲😳|confused worried frown surprised shocked wow flushed
🥺|pleading puppy eyes please
😦😧😨😰😥😢😭|fear scared anxious cry sad tears sob
😱|scream scared
😖😣😞😓😩😫🥱|upset tired frustrated yawn
😤😠😡🤬|angry mad rage pout swear
😈👿|devil evil imp
💀|skull dead death
👻|ghost
👽|alien
🤖|robot
💩|poop
🤡|clown
👹👺|ogre goblin monster
🫠|melting
🫡|salute
🥹|touched grateful
👋🤚|wave hello hi bye hand
✋🖐|stop hand high five
👌🤌🤏|ok perfect pinch
✌🤞🤟🤘🤙|peace victory crossed fingers rock call
👈👉👆👇☝|point finger
👍|thumbs up like yes good
👎|thumbs down dislike no bad
✊👊🤛🤜|fist punch bump
👏🙌|clap applause hooray hands
🙏|pray please thanks thank you
🤝|handshake deal
💪|muscle strong flex
💅|nails polish
👀|eyes look
👁|eye
👅👄|tongue mouth lips
🧠|brain
👶🧒👦👧|baby child kid boy girl
👨👩🧑|man woman person
🧓👴👵|old elder grandma grandpa
🤷🤦|shrug facepalm
🙋🙇|raise hand bow
💃🕺|dance dancing
🤰|pregnant
👸🤴|prince princess royal
🎅🤶|santa claus christmas
🧙🧚🧛🧜🧝🧞🧟|wizard fairy vampire mermaid elf genie zombie fantasy
❤|red heart love
🧡|orange heart
💛|yellow heart
💚|green heart
💙|blue heart
💜|purple heart
🖤|black heart
🤍|white heart
🤎|brown heart
💔|broken heart sad
💕💞💓💗💖💘💝|hearts love sparkling pink
💋💌|kiss love letter
💯|hundred perfect score
💢|anger
💥|boom collision bang
💫✨|sparkles stars dizzy magic
💦💧|sweat water drops
💨|dash wind
💬💭|speech bubble comment thought
💤|zzz sleep
🐶🐕🐩|dog puppy
🐱🐈|cat kitten
🐭🐁🐹|mouse hamster
🐰🐇|rabbit bunny
🦊|fox
🐻🐼🐨|bear panda koala
🐯🦁|tiger lion
🐮🐄|cow
🐷🐖|pig
🐸|frog
🐵🙈🙉🙊🐒|monkey
🐔🐣🐤🐥🐓|chicken chick bird
🐧🐦|penguin bird
🦅🦆🦉🦢|eagle duck owl swan bird
🦇|bat
🐺|wolf
🐴🦄|horse unicorn
🐝🐛🦋🐌🐞|bee bug butterfly snail ladybug insect
🐢🐍🦎|turtle snake lizard
🐙🦑🦀🦞🦐|octopus squid crab lobster shrimp
🐠🐟🐡🐬🐳🐋🦈|fish dolphin whale shark ocean
🐘🦒🦓🦘|elephant giraffe zebra kangaroo
🌹🌺🌻🌼🌷💐🌸|flower rose bouquet blossom
🌲🌳🌴🌵🍀🍁🍂🍃🌿|tree plant leaf nature clover
🍎🍏|apple fruit
🍊🍋🍌🍉🍇🍓🍒🍑🍍🥭🥝|fruit orange lemon banana watermelon grapes strawberry cherry peach pineapple mango kiwi
🍅🥑🥕🌽🥔🍆|vegetable tomato avocado carrot corn potato eggplant
🍞🥐🥖🥞🧇|bread croissant baguette pancake waffle breakfast
🧀|cheese
🍔🍟🌭🍕|burger fries hot dog pizza fast food
🌮🌯|taco burrito
🍗🍖🥓🥩|chicken meat bacon steak
🍳|egg cooking
🍣🍱🍜🍝🍛🍚🍙|sushi ramen pasta noodles rice curry
🍦🍧🍨🍩🍪🎂🍰🧁🍫🍬🍭🍮🍯|dessert sweet ice cream donut cookie cake cupcake chocolate candy lollipop pudding honey
☕🍵|coffee tea hot drink
🍺🍻🍷🍸🍹🥂🍾|beer wine cocktail champagne cheers drink alcohol
🥤🧃🧋|soda juice boba
⚽🏀🏈⚾🎾🏐🏉🎱🏓🏸|ball sport soccer football basketball baseball tennis volleyball
🥊🥋|boxing karate
⛳🏌|golf
🏆🏅🥇🥈🥉|trophy medal winner first place
🎮🕹|game controller video game
🎲🎯🎰🧩|dice dart slot puzzle
🎸🎹🎺🎻🥁🎷🎤🎧🎼🎵🎶|music guitar piano trumpet violin drum sax mic headphones note song
🎬🎥📷📸|movie camera film photo
🎨|art palette paint
🎃|halloween pumpkin
🎄|christmas tree
🎆🎇🧨|fireworks
🎈🎉🎊🎁🎀|party balloon confetti gift present birthday
🌍🌎🌏🌐|world earth globe
🏠🏡🏢🏰|house home building castle
⛪🕌|church mosque
🚗🚕🚙🚌🏎|car taxi bus race
🚓🚔🚨|police siren
🚑🚒|ambulance fire truck
🚲🛵🏍|bike scooter motorcycle
✈🛫🛬|airplane plane flight travel
🚀🛸|rocket ufo space
🚂🚆🚄|train
⛵🚤🚢|boat ship sailboat
⚓|anchor
🌙🌛🌜🌚🌝🌞|moon sun face
🌑🌒🌓🌔🌕🌖🌗🌘|moon phase
☀🌤⛅|sun sunny weather
☁🌧⛈🌩🌨|cloud rain storm thunder snow weather
⚡|lightning bolt electric
❄☃⛄|snow snowman cold winter
🔥|fire hot lit flame
🌈|rainbow
☔🌂|umbrella rain
🌊|wave ocean sea
⭐🌟🌠|star shooting
⏰⏱⏲⌚⌛⏳🕰|clock time alarm watch hourglass
📱📲☎📞|phone mobile call
💻🖥⌨🖱|computer laptop keyboard mouse
🔋🔌|battery plug power
💡🔦🕯|light bulb idea flashlight candle
📷📹|camera video
📺📻|tv radio
🔍🔎|search magnifier zoom
🔒🔓🔐🔑🗝|lock key unlock security
🔔🔕|bell notification mute
📚📖📕📗📘📙📓📒|book books read
📝✏✒🖊🖋|pencil pen write note
📌📍📎|pin pushpin paperclip
✂|scissors cut
📦📫📪📬|package mail box
✉📧📨📩|email envelope mail message
💰💵💴💶💷💸💳|money cash dollar credit card pay
💎💍|diamond gem ring
👑|crown king queen
👓🕶|glasses sunglasses
👔👕👖👗👘|clothes shirt pants dress
👟👠👡👢|shoes sneakers heels boots
👜👛🎒|bag purse backpack
🎩🧢🎓|hat cap graduation
🔨🛠🔧⚙|tool hammer wrench gear settings
💊💉🩸🩹|medicine pill syringe blood bandage
🧪🔬🔭|science lab microscope telescope
🚪🛏🛋🚽🚿🛁|door bed couch toilet shower bath
🧹🧺🧼|clean broom laundry soap
🛒|cart shopping
💣|bomb
🔫|gun
⚠🚫⛔|warning forbidden no stop
✅☑✔|check done yes correct
❌❎|cross no wrong
❓❔|question
❗❕‼⁉|exclamation important
➕➖➗✖|plus minus divide multiply math
♻|recycle
🔴🟠🟡🟢🔵🟣⚫⚪🟤|circle color dot
🟥🟧🟨🟩🟦🟪⬛⬜🟫|square color
⬆↗➡↘⬇↙⬅↖|arrow direction
🔃🔄🔁🔂🔀|repeat loop refresh shuffle
▶⏩⏸⏹⏺|play pause stop record
🔊🔉🔈🔇|volume sound speaker mute
🏁🚩🎌🏴🏳|flag
♀♂⚧|gender female male
©®™|copyright trademark
🆕🆒🆓🆗🆘🔝🔜|new cool free ok sos top soon
🔞|adult 18
🏧|atm
🔱|trident
🔰|beginner
";

fn names() -> &'static HashMap<char, &'static str> {
    static N: std::sync::OnceLock<HashMap<char, &'static str>> = std::sync::OnceLock::new();
    N.get_or_init(|| {
        let mut m = HashMap::new();
        for line in NAMES.lines() {
            let Some((chars, words)) = line.split_once('|') else { continue };
            for c in chars.chars().filter(|c| *c != '\u{FE0F}' && *c != '\u{200D}') {
                m.entry(c).or_insert(words);
            }
        }
        m
    })
}

/// What a picker row shows: a group heading, or up to `COLS` emoji (item indices).
#[derive(Clone)]
enum Row {
    Head(usize),
    Cells(Vec<usize>),
}

/// Extra keywords matching `niri-emoji-picker` for emoji that shortcodes miss.
fn extra_keywords(text: &str) -> &'static str {
    let base = text.chars().next().and_then(|c| names().get(&c)).copied().unwrap_or("");
    if text == "🫩" {
        "exhausted tired fatigued sleepy weary baggy eyes eyebags"
    } else {
        base
    }
}

/// All standard GitHub/Discord/Slack shortcodes for an emoji (via the `emojis` crate).
fn crate_shortcodes(text: &str) -> impl Iterator<Item = &'static str> {
    emojis::get(text).into_iter().flat_map(|e| e.shortcodes())
}

/// Rows for a query (every group when empty), and the emoji in order.
fn rows(q: &str) -> (Vec<Row>, Vec<usize>) {
    let q_norm = q.replace('_', " ");
    let words: Vec<&str> = q_norm.split_whitespace().collect();
    let hit = |it: &Item| {
        if words.is_empty() {
            return true;
        }
        let extra = extra_keywords(&it.text);
        let mut hay = format!("{} {} {}", it.name, extra, GROUPS[it.group].1.to_lowercase());
        for sc in crate_shortcodes(&it.text) {
            hay.push(' ');
            hay.push_str(&sc.replace('_', " "));
        }
        words.iter().all(|w| hay.contains(w))
    };
    let (mut rows, mut flat) = (Vec::new(), Vec::new());
    for g in 0..GROUPS.len() {
        let list: Vec<usize> = items().iter().enumerate().filter(|(_, it)| it.group == g && hit(it)).map(|(i, _)| i).collect();
        if list.is_empty() {
            continue;
        }
        if words.is_empty() {
            rows.push(Row::Head(g));
        }
        for chunk in list.chunks(COLS) {
            rows.push(Row::Cells(chunk.to_vec()));
        }
        flat.extend(list);
    }
    (rows, flat)
}

const COLS: usize = 9;
const ROW_H: f32 = 36.;
/// The grid's exact width: the list measures rows by it, so nothing is clipped at the edge.
const GRID_W: f32 = COLS as f32 * 36.;
/// The tone swatches: no tone, then light → dark.
const TONE_HANDS: [&str; 6] = ["\u{270B}", "\u{270B}\u{1F3FB}", "\u{270B}\u{1F3FC}", "\u{270B}\u{1F3FD}", "\u{270B}\u{1F3FE}", "\u{270B}\u{1F3FF}"];

struct PickerState {
    input: Entity<InputState>,
    /// Arrow-key cursor into the visible emoji; only drawn once the keyboard is used.
    sel: usize,
    nav: bool,
    tone: usize,
    scroll: UniformListScrollHandle,
    _sub: Subscription,
}

/// Turn a Unicode emoji name (`"rolling on the floor laughing"`) into a `:shortcode:` (`"rolling_on_the_floor_laughing"`).
pub fn shortcode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut sep = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if sep && !out.is_empty() {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
            sep = false;
        } else if ch == '+' || ch == '-' || ch == ' ' || ch == '_' {
            sep = true;
        }
    }
    out
}

/// Emoji matching a typed `:query` (without the leading `:`), best matches first.
/// Matches standard GitHub/Discord/Slack shortcodes (`emojis` crate, e.g. `:sob:` -> 😭),
/// Unicode names, and local keyword aliases, applying the saved skin tone when available.
pub fn search_shortcodes(query: &str, limit: usize) -> Vec<(String, String)> {
    let q = query.trim().to_ascii_lowercase().replace('-', "_");
    if q.is_empty() {
        return Vec::new();
    }
    let tone = crate::settings::emoji_tone();
    let mut matches: Vec<(u8, usize, String, String)> = Vec::new();
    let mut seen = HashSet::new();
    for it in items() {
        let name_code = shortcode(it.name);
        let mut best: Option<(u8, String)> = None;
        let mut consider = |rank: u8, label: &str| {
            if best.as_ref().is_none_or(|(r, _)| rank < *r) {
                best = Some((rank, label.to_owned()));
            }
        };
        for sc in crate_shortcodes(&it.text) {
            let sc_norm = sc.to_ascii_lowercase();
            if sc_norm == q {
                consider(0, sc);
            } else if sc_norm.starts_with(&q) {
                consider(2, sc);
            } else if sc_norm.contains(&q) {
                consider(6, sc);
            }
        }
        if !name_code.is_empty() {
            if name_code == q {
                consider(1, &name_code);
            } else if name_code.starts_with(&q) {
                consider(3, &name_code);
            } else if name_code.contains(&q) {
                consider(6, &name_code);
            }
        }
        let extra = extra_keywords(&it.text);
        if !extra.is_empty() {
            let display = crate_shortcodes(&it.text).next().map(str::to_owned).unwrap_or_else(|| name_code.clone());
            if extra.split_whitespace().any(|w| w == q) {
                consider(4, &display);
            } else if extra.split_whitespace().any(|w| w.starts_with(&q)) {
                consider(5, &display);
            }
        }
        if let Some((rank, label)) = best {
            let emoji = shown(it, tone).to_owned();
            if !label.is_empty() && seen.insert(emoji.clone()) {
                matches.push((rank, label.len(), label, emoji));
            }
        }
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    matches.into_iter().take(limit).map(|(_, _, code, emoji)| (code, emoji)).collect()
}

/// Exact `:code:` lookup for auto-replace on closing colon.
pub fn exact_shortcode(query: &str) -> Option<String> {
    let q = query.trim().to_ascii_lowercase().replace('-', "_");
    if q.len() < 2 {
        return None;
    }
    let tone = crate::settings::emoji_tone();
    // 1. Standard GitHub/Discord/Slack shortcode (e.g. :sob: -> 😭, :thumbsup: -> 👍)
    if let Some(e) = emojis::get_by_shortcode(&q) {
        let s = e.as_str();
        if let Some(it) = items().iter().find(|it| it.text == s) {
            return Some(shown(it, tone).to_owned());
        }
        return Some(s.to_owned());
    }
    // 2. Exact Unicode name shortcode (e.g. :loudly_crying_face: -> 😭)
    for it in items() {
        if shortcode(it.name) == q {
            return Some(shown(it, tone).to_owned());
        }
    }
    // 3. Extra keyword alias (e.g. :exhausted: -> 🫩)
    for it in items() {
        if extra_keywords(&it.text).split_whitespace().any(|w| w == q) {
            return Some(shown(it, tone).to_owned());
        }
    }
    None
}

/// The emoji an item is with the picked skin tone.
fn shown(it: &Item, tone: usize) -> &str {
    match (&it.tones, tone) {
        (Some(t), 1..=5) => &t[tone - 1],
        _ => &it.text,
    }
}

/// A 340 × 360 panel: search, skin tone, group tabs, then the emoji (only rows on screen are
/// built). State lives as long as the panel keeps being drawn. `on_pick` gets the emoji's text.
pub(crate) fn quick_reaction_settings(window: &mut Window, cx: &mut App) -> (String, AnyElement, Option<AnyElement>) {
    let selected = window.use_keyed_state("settings-reaction-slot", cx, |_, _| None::<usize>);
    let active = *selected.read(cx);
    let t = theme(cx).clone();
    let caption = "Select an emoji to replace it".to_owned();
    let buttons = div().flex().gap_1().children(crate::settings::quick_reactions().into_iter().enumerate().map(|(slot, emoji)| {
            let selected = selected.clone();
            div().id(ElementId::NamedInteger("settings-reaction".into(), slot as u64))
                .aria_label(format!("Quick reaction {}: {emoji}", slot + 1))
                .size(px(34.)).flex().items_center().justify_center().rounded(radius::MD)
                .cursor_pointer().when(active == Some(slot), |d| d.bg(t.surface4))
                .hover(|d| d.bg(t.surface4))
                .on_click(move |_, _, cx| selected.update(cx, |value, cx| {
                    *value = (active != Some(slot)).then_some(slot);
                    cx.notify();
                }))
                .child(emoji_image(emoji, 23., cx))
        })).into_any_element();
    let drawer = active.map(|slot| {
        let dismiss = selected.clone();
        let progress = crate::classic::widgets::enter("settings-reaction-drawer-in", motion::Spring::SNAPPY, window, cx);
        div().id("settings-reaction-drawer").self_start()
            .relative().top(px((1. - progress) * 8.)).opacity(progress)
            .on_mouse_down_out(move |_, _, cx| dismiss.update(cx, |value, cx| {
                *value = None;
                cx.notify();
            }))
            .child(picker("settings-reaction-emoji", move |emoji, _, cx| {
                if let Some(c) = emoji.chars().next() {
                    crate::settings::set_quick_reaction(slot, c);
                    selected.update(cx, |value, cx| { *value = None; cx.notify(); });
                    cx.refresh_windows();
                }
            }, window, cx)).into_any_element()
    });
    (caption, buttons, drawer)
}

/// Settings control for the emoji used when double-clicking a message bubble.
/// Defaults to `quick_reactions()[0]` until overridden.
pub(crate) fn double_click_reaction_settings(window: &mut Window, cx: &mut App) -> (String, AnyElement, Option<AnyElement>) {
    let open = window.use_keyed_state("settings-dbl-reaction-open", cx, |_, _| false);
    let is_open = *open.read(cx);
    let custom = crate::settings::custom_double_click_reaction();
    let first = crate::settings::quick_reactions()[0];
    let active = crate::settings::double_click_reaction();
    let t = theme(cx).clone();
    let caption = if custom.is_some_and(|c| c != first) {
        "Custom emoji for double-clicking messages".to_owned()
    } else {
        "Follows the first emoji in your reaction toolbar".to_owned()
    };
    let toggle = open.clone();
    let reset = open.clone();
    let controls = div()
        .flex()
        .items_center()
        .gap_2()
        .when(custom.is_some_and(|c| c != first), |d| {
            d.child(
                div()
                    .id("settings-dbl-reaction-reset")
                    .aria_label(format!("Use {first}"))
                    .px_2()
                    .py_1()
                    .rounded(radius::MD)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .type_style(Type::Caption)
                    .text_color(t.text_secondary)
                    .hover(|d| d.bg(t.surface4).text_color(t.text))
                    .on_click(move |_, _, cx| {
                        crate::settings::set_double_click_reaction(None);
                        reset.update(cx, |v, cx| {
                            *v = false;
                            cx.notify();
                        });
                        cx.refresh_windows();
                    })
                    .child("Use")
                    .child(emoji_image(first, 14., cx)),
            )
        })
        .child(
            div()
                .id("settings-dbl-reaction")
                .aria_label(format!("Double-click reaction: {active}"))
                .size(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::MD)
                .cursor_pointer()
                .when(is_open, |d| d.bg(t.surface4))
                .hover(|d| d.bg(t.surface4))
                .on_click(move |_, _, cx| {
                    toggle.update(cx, |v, cx| {
                        *v = !*v;
                        cx.notify();
                    })
                })
                .child(emoji_image(active, 23., cx)),
        )
        .into_any_element();
    let drawer = is_open.then(|| {
        let dismiss = open.clone();
        let progress = crate::classic::widgets::enter("settings-dbl-reaction-drawer-in", motion::Spring::SNAPPY, window, cx);
        div()
            .id("settings-dbl-reaction-drawer")
            .self_start()
            .relative()
            .top(px((1. - progress) * 8.))
            .opacity(progress)
            .on_mouse_down_out(move |_, _, cx| {
                dismiss.update(cx, |v, cx| {
                    *v = false;
                    cx.notify();
                })
            })
            .child(
                picker(
                    "settings-dbl-reaction-emoji",
                    move |emoji, _, cx| {
                        if let Some(c) = emoji.chars().next() {
                            crate::settings::set_double_click_reaction(Some(c));
                            open.update(cx, |v, cx| {
                                *v = false;
                                cx.notify();
                            });
                            cx.refresh_windows();
                        }
                    },
                    window,
                    cx,
                ),
            )
            .into_any_element()
    });
    (caption, controls, drawer)
}

pub fn picker(id: &'static str, on_pick: impl Fn(&str, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let t = theme(cx).clone();
    let on_pick: Rc<dyn Fn(&str, &mut Window, &mut App)> = Rc::new(on_pick);
    let st = window.use_keyed_state(ElementId::Name(format!("{id}-state").into()), cx, |window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search emoji"));
        input.update(cx, |i, cx| i.focus(window, cx));
        let _sub = cx.subscribe(&input, |s: &mut PickerState, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                s.sel = 0;
                s.nav = false;
                s.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        });
        PickerState { input, sel: 0, nav: false, tone: crate::settings::emoji_tone(), scroll: UniformListScrollHandle::new(), _sub }
    });
    let (input, sel, nav, tone, scroll) = {
        let s = st.read(cx);
        (s.input.clone(), s.sel, s.nav, s.tone, s.scroll.clone())
    };
    let query = input.read(cx).value().trim().to_lowercase();
    let searching = !query.is_empty();
    let (rows, flat) = rows(&query);
    let (rows, flat) = (Rc::new(rows), Rc::new(flat));
    // Row of each emoji (keyboard reveal) and of each heading (tabs).
    let mut row_of = Vec::with_capacity(flat.len());
    let mut head_row = [usize::MAX; GROUPS.len()];
    for (r, row) in rows.iter().enumerate() {
        match row {
            Row::Head(g) => head_row[*g] = r,
            Row::Cells(c) => row_of.extend(std::iter::repeat_n(r, c.len())),
        }
    }
    let pos: Rc<HashMap<usize, usize>> = Rc::new(flat.iter().enumerate().map(|(i, it)| (*it, i)).collect());
    let grid = {
        let (rows, pos, on_pick, t) = (rows.clone(), pos.clone(), on_pick.clone(), t.clone());
        uniform_list(ElementId::Name(format!("{id}-grid").into()), rows.len(), move |range, _, cx| {
            range
                .map(|r| match &rows[r] {
                    Row::Head(g) => div().w(px(GRID_W)).h(px(ROW_H)).px_1().flex().items_end().pb_1().type_style(Type::Caption).text_color(t.text_secondary).child(GROUPS[*g].1).into_any_element(),
                    Row::Cells(cells) => div()
                        .w(px(GRID_W))
                        .h(px(ROW_H))
                        .flex()
                        .flex_row()
                        .children(cells.iter().map(|&it| {
                            let text = shown(&items()[it], tone).to_owned();
                            let i = pos.get(&it).copied().unwrap_or(0);
                            let hl = (nav || searching) && i == sel;
                            let f = on_pick.clone();
                            let pick = text.clone();
                            div()
                                .id(ElementId::NamedInteger("emoji-cell".into(), it as u64))
                                .size(px(36.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(radius::MD)
                                .cursor_pointer()
                                .bg(gpui_kit::hsla(0., 0., 0.5, if hl { 0.15 } else { 0. }))
                                .hover(|s| s.bg(gpui_kit::hsla(0., 0., 0.5, 0.15)))
                                .on_click(move |_, window, cx| f(&pick, window, cx))
                                .child(emoji_str_image(&text, 26., cx))
                        }))
                        .into_any_element(),
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&scroll)
        .w(px(GRID_W))
        .h_full()
    };
    let body = if flat.is_empty() {
        div().flex_1().pt_6().flex().justify_center().type_style(Type::Callout).text_color(t.text_secondary).child("No emoji found").into_any_element()
    } else {
        div().flex_1().min_h_0().flex().justify_center().child(grid).into_any_element()
    };
    let search_box = div()
        .flex_1()
        .h(px(34.))
        .px_3()
        .rounded(radius::FULL)
        .bg(t.surface2)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .type_style(Type::Body)
        .text_color(t.text)
        .child(ui::icon("search", 16., t.text_secondary))
        .child(div().flex_1().min_w_0().child(Input::new(&input)));
    // Skin tone for every emoji that has one (remembered).
    let tones = div().flex().flex_row().gap(px(2.)).children(TONE_HANDS.iter().enumerate().map(|(i, hand)| {
        let st = st.clone();
        div()
            .id(ElementId::NamedInteger(format!("{id}-tone").into(), i as u64))
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::MD)
            .cursor_pointer()
            .when(i == tone, |d| d.bg(gpui_kit::hsla(0., 0., 0.5, 0.2)))
            .hover(|s| s.bg(gpui_kit::hsla(0., 0., 0.5, 0.15)))
            .on_click(move |_, _, cx| {
                crate::settings::save_emoji_tone(i);
                st.update(cx, |s, cx| {
                    s.tone = i;
                    cx.notify();
                });
            })
            .child(emoji_str_image(hand, 18., cx))
    }));
    let tabs = (!searching).then(|| {
        div().flex_shrink_0().flex().flex_row().justify_between().px_2().pt_1().children(GROUPS.iter().enumerate().filter(|(g, _)| head_row[*g] != usize::MAX).map(|(g, (_, label))| {
            let (scroll, at) = (scroll.clone(), head_row[g]);
            let first = items().iter().find(|it| it.group == g).map(|it| it.text.clone()).unwrap_or_default();
            ui::ink::tooltip(
                div()
                    .id(ElementId::NamedInteger(format!("{id}-tab").into(), g as u64))
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::MD)
                    .cursor_pointer()
                    .hover(|s| s.bg(gpui_kit::hsla(0., 0., 0.5, 0.15)))
                    .on_click(move |_, _, _| scroll.scroll_to_item(at, ScrollStrategy::Top))
                    .child(emoji_str_image(&first, 20., cx)),
                Some((*label).into()),
                None,
            )
        }))
    });
    div()
        .id(id)
        .w(px(360.))
        .h(px(380.))
        .rounded(radius::XL)
        .bg(t.surface3)
        .shadow(t.e2())
        .flex()
        .flex_col()
        .occlude()
        .capture_key_down(move |e, window, cx| {
            let k = &e.keystroke;
            if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
                return;
            }
            match k.key.as_str() {
                // First Esc clears the search; with nothing to clear it falls through and closes.
                "escape" if searching => {
                    input.update(cx, |i, cx| i.set_value("", window, cx));
                    cx.stop_propagation();
                }
                // Left/Right belong to the search caret once something is typed.
                key @ ("left" | "right" | "up" | "down") if !flat.is_empty() && !(matches!(key, "left" | "right") && !input.read(cx).value().is_empty()) => {
                    let last = flat.len() - 1;
                    let to = match key {
                        "left" => sel.saturating_sub(1),
                        "right" => (sel + 1).min(last),
                        "up" => sel.saturating_sub(COLS),
                        _ => (sel + COLS).min(last),
                    };
                    let row = row_of[to];
                    st.update(cx, |s, cx| {
                        s.sel = to;
                        s.nav = true;
                        s.scroll.scroll_to_item(row, ScrollStrategy::Center);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
                "enter" => {
                    if let Some(&it) = flat.get(sel) {
                        on_pick(shown(&items()[it], tone), window, cx);
                    }
                    cx.stop_propagation();
                }
                _ => {}
            }
        })
        .child(div().mx_2().mt_2().flex().flex_row().items_center().gap_2().child(search_box).child(tones))
        .children(tabs)
        .child(body)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_group_has_emoji() {
        let (rows, flat) = super::rows("");
        assert!(flat.len() > 1500 && rows.len() > 150);
        let (_, hits) = super::rows("thumbs up");
        assert!(!hits.is_empty());
    }

    #[test]
    fn shortcode_search_and_exact_match() {
        assert_eq!(super::shortcode("rolling on the floor laughing"), "rolling_on_the_floor_laughing");
        assert_eq!(super::exact_shortcode("fire").as_deref(), Some("🔥"));
        assert_eq!(super::exact_shortcode("red_heart").as_deref(), Some("❤️"));
        assert_eq!(super::exact_shortcode("a"), None);
        assert_eq!(super::exact_shortcode("not_an_emoji_xyz"), None);
        let hits = super::search_shortcodes("fir", 5);
        assert_eq!(hits.first().map(|(c, _)| c.as_str()), Some("fire"));
        // Shortcodes matching niri-emoji-picker (`emojis` crate + 🫩 aliases)
        assert_eq!(super::exact_shortcode("sob").as_deref(), Some("😭"));
        assert_eq!(super::search_shortcodes("sob", 5).first().map(|(c, e)| (c.as_str(), e.as_str())), Some(("sob", "😭")));
        assert!(super::rows("sob").1.iter().any(|&i| super::items()[i].text == "😭"));
        assert_eq!(super::exact_shortcode("rofl").as_deref(), Some("🤣"));
        assert_eq!(super::exact_shortcode("exhausted").as_deref(), Some("🫩"));
    }
}
