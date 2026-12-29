//! What Deepdive's window looks like. Everything is drawn by hand, in sizes for a screen at 100 %.
use crate::{gfx::{Canvas, Dib}, lang::t};

/// The panel with some room around it.
pub const PAD: f32 = 26.0;
pub const W: f32 = 440.0;
pub const FULL: f32 = 706.0;
/// The cloud and its pill take this much room above the card.
pub const TOP: f32 = 86.0;
/// Cloud colors from rim to core: Claude is blue, Gemini violet, a muted microphone gray.
pub const TINTS: [[u32; 3]; 3] = [[0xD4EEFF, 0x4FB6FF, 0x1478F0], [0xE9DEFF, 0xA57EFF, 0x6C3CF0], [0xDDDDE2, 0xA9A9B2, 0x85858F]];
const PILL: u32 = 0xECF3F5F8;
const PILL_INK: u32 = 0xFF26282C;
/// The usual look: plain black and white, flat, no glass. The first look with the cloud and the glass comes back when the
/// program's file has v1 in its name.
pub static V2: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub fn v2() -> bool { V2.load(std::sync::atomic::Ordering::SeqCst) }
/// Looks at the name of the program once, at the start.
pub fn choose() {
    let named = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase())).is_some_and(|n| n.contains("v1"));
    V2.store(!named && !std::env::var("DEEPDIVE_UI").is_ok_and(|v| v == "1"), std::sync::atomic::Ordering::SeqCst);
}
const BLUE: u32 = 0xFF0A6FE8;
/// Who can answer, in the order of the switch.
pub const BRAINS: [&str; 5] = ["Claude", "OpenAI", "Gemini", "OpenRouter", "Local"];
pub const SPEEDS: [&str; 3] = ["Blitz", "Schnell", "Gründlich"];
pub const IDEAS: [&str; 3] = ["Was siehst du auf meinem Bildschirm?", "Erklär mir das Programm, das gerade offen ist", "Öffne den Editor"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { Close, Minimize, Fold, Mic, Send, Stop, Speed(usize), Voice, Login, Idea(usize), Brain(usize), Model, ModelPage, ModelEnd, Lang, Access(bool), Key, KeyPage, KeyDrop, KeyEnd, Credit, Bill, CreditEnd }
#[derive(Clone, Copy, PartialEq)]
pub enum Who { User, Claude, Note }
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Mic { #[default] Off, On, Muted }

#[derive(Default)]
pub struct View {
    /// Live subtitles are on.
    pub subs: bool,
    /// Standing orders are being watched.
    pub watch: bool,
    pub dark: bool,
    /// See-through, because glass is laid below.
    pub glass: bool,
    /// 0 is the small bar, 1 the whole window.
    pub open: f32,
    pub says: Vec<(Who, String)>,
    pub sizes: Vec<(usize, f32, f32)>,
    /// What the user is saying right now.
    pub live: String,
    /// Distance from the newest message.
    pub scroll: f32,
    pub busy: bool, pub talking: bool, pub mic: Mic, pub login: bool, pub voice: bool, pub speed: usize,
    /// A short message in the header, such as "Kopiert".
    pub flash: String,
    /// Gemini Live is chosen instead of Claude, and whether the card for its key is open.
    pub gemini: bool, pub keying: bool, pub has_key: bool,
    /// Which place of the switch is chosen (see BRAINS), the model of that maker, and whether the card for it is open.
    pub brain: usize, pub model: String, pub modeling: bool,
    /// The card for the credit at Google is open, and about how many francs are left, if the user said what they loaded.
    pub crediting: bool, pub credit: Option<f64>,
    /// The tools steer the computer: the card is away, and clicks go through the cloud.
    pub steer: bool,
    /// The user gave full access: no question per program.
    pub full: bool,
    /// Told by the tools: 2 they wait for the user, 3 they ask something.
    pub told: u8,
    /// Shows the last answer in a big bubble while the card is closed.
    pub cap: bool, pub linking: bool,
    /// From 0 to 1 while the cloud appears, and how much color it has.
    pub birth: f32, pub lively: f32,
    pub hot: Option<Act>,
    /// The plain look.
    pub v2: bool,
    pub hits: Vec<([f32; 4], Act)>,
    /// Where the pill was drawn last.
    pub pill: [f32; 4],
}
/// `lead` is the color of what the user says and sends, `over` the ink on it and on a chosen place of a switch.
struct Skin { panel: u32, edge: u32, ink: u32, soft: u32, bubble: u32, field: u32, rim: u32, chip: u32, lead: u32, over: u32, v2: bool }
impl Skin {
    /// A button with words on it.
    fn button(&self, c: &Canvas, b: [f32; 4], hot: bool, round: f32) {
        if !self.v2 { return c.fill(if hot { self.rim } else { self.bubble }, b, round) }
        if hot { c.fill(self.bubble, b, b[3] / 2.0); }
        c.frame(self.rim, [b[0] + 0.5, b[1] + 0.5, b[2] - 1.0, b[3] - 1.0], b[3] / 2.0, 1.0);
    }
    /// The bed of a switch with several places.
    fn bed(&self, c: &Canvas, r: [f32; 4]) {
        if self.v2 { c.frame(self.rim, [r[0] + 0.5, r[1] + 0.5, r[2] - 1.0, r[3] - 1.0], r[3] / 2.0, 1.0) } else { c.fill(self.bubble, r, 9.0) }
    }
    /// The chosen place of a switch. Gives the ink for its words.
    fn chosen(&self, c: &Canvas, b: [f32; 4], warn: bool) -> u32 {
        if self.v2 {
            c.fill(if warn { 0xFFE0882E } else { self.chip }, [b[0] + 3.0, b[1] + 3.0, b[2] - 6.0, b[3] - 6.0], (b[3] - 6.0) / 2.0);
            return if warn { 0xFFFFFFFF } else { self.over }
        }
        c.fill(0x18000000, [b[0] + 2.0, b[1] + 3.0, b[2] - 4.0, 26.0], 7.5);
        c.fill(if warn { 0xFFE0882E } else { self.chip }, [b[0] + 2.0, b[1] + 2.0, b[2] - 4.0, 26.0], 7.5);
        if warn { 0xFFFFFFFF } else { self.ink }
    }
}

fn alpha(c: u32, a: f32) -> u32 { (((c >> 24) as f32 * a.clamp(0.0, 1.0)) as u32) << 24 | c & 0xFFFFFF }
fn middle(c: &Canvas, ink: u32, r: [f32; 4], size: f32, bold: bool, t: &str) {
    let (w, h) = c.text(0, [0.0, 0.0, 900.0, 90.0], size, bold, t);
    c.text(ink, [r[0] + (r[2] - w) / 2.0, r[1] + (r[3] - h) / 2.0, w + 8.0, h + 2.0], size, bold, t);
}
/// The cloud with its pill, as Deepdive shows itself at the top of the screen. `cx` is the middle, `top` the upper end.
/// Gives back where the pill and its stop button are.
pub fn badge(c: &Canvas, cx: f32, top: f32, text: &str, tint: usize, lively: f32, t: f32, shimmer: bool, birth: f32, v2: bool) -> ([f32; 4], [f32; 4]) {
    let (back, ink, band, knob, mark) = if v2 { (0xF2101012, 0xFFFFFFFF, 0xFF85858C, 0xFFFFFFFF, 0xFF000000) } else { (PILL, PILL_INK, 0xFFA4A9B1, 0xFF000000, 0xFFFFFFFF) };
    let (pill, stop) = pill_at(c, cx, top, text);
    let grow = 1.0 - (1.0 - birth.clamp(0.0, 1.0)).powi(3);
    let a = ((birth - 0.55) / 0.45).clamp(0.0, 1.0);
    if a > 0.0 {
        let [x, y, w, h] = pill;
        for i in 0..4 { c.fill(alpha(0x0C000000, a), [x - i as f32, y + 1.0, w + 2.0 * i as f32, h + i as f32], h / 2.0 + i as f32); }
        c.fill(alpha(back, a), pill, h / 2.0);
        c.frame(alpha(if v2 { 0x38FFFFFF } else { 0x50FFFFFF }, a), [x + 0.5, y + 0.5, w - 1.0, h - 1.0], h / 2.0, 1.0);
        let (tw, th) = c.text(0, [0.0, 0.0, 900.0, 40.0], 11.5, true, text);
        let at = [x + 11.0, y + (h - th) / 2.0, tw + 6.0, th + 2.0];
        c.text(alpha(ink, a), at, 11.5, true, text);
        if shimmer {
            // A lighter band runs over the words while something is going on.
            c.clip(Some([x + (t * 1.6 % 1.0) * (tw + 60.0) - 20.0, y, 24.0, h]));
            c.text(alpha(band, a), at, 11.5, true, text);
            c.clip(None);
        }
        let (sx, sy) = (stop[0] + stop[2] / 2.0, stop[1] + stop[3] / 2.0);
        c.disc(alpha(knob, a), sx, sy, 7.5);
        c.fill(alpha(mark, a), [sx - 2.8, sy - 2.8, 5.6, 5.6], 1.4);
    }
    if grow > 0.02 { if v2 { c.orb(cx, top + 25.0, 25.0 * grow, TINTS[tint.min(2)], lively, t) } else { c.cloud(cx, top + 25.0, 25.0 * grow, TINTS[tint.min(2)], lively, t) } }
    (pill, stop)
}
fn pill_at(c: &Canvas, cx: f32, top: f32, text: &str) -> ([f32; 4], [f32; 4]) {
    let w = c.text(0, [0.0, 0.0, 900.0, 40.0], 11.5, true, text).0 + 11.0 + 8.0 + 16.0 + 4.0;
    let pill = [cx - w / 2.0, top + 47.0, w, 23.0];
    (pill, [pill[0] + w - 22.0, pill[1] + 1.5, 20.0, 20.0])
}
/// The end of a long text, cut at a word.
fn tail(t: &str, n: usize) -> String {
    let all: Vec<char> = t.trim().chars().collect();
    if all.len() <= n { return all.into_iter().collect() }
    let from = all.len() - n;
    let cut = all[from..].iter().position(|c| c.is_whitespace()).map_or(from, |i| from + i + 1);
    format!("…{}", all[cut..].iter().collect::<String>())
}
fn inside(r: [f32; 4], x: f32, y: f32) -> bool { x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3] }

/// About so many francs, written the way people here write money.
pub fn euros(v: f64) -> String { format!("≈ ${:.2}", v) }

impl View {
    fn skin(&self) -> Skin {
        if self.v2 && self.dark { return Skin { panel: 0xFC121214, edge: 0x26FFFFFF, ink: 0xFFF3F3F3, soft: 0xFF8E8E93, bubble: 0xFF26262A, field: 0xFF1D1D20, rim: 0xFF333338, chip: 0xFFF3F3F3, lead: 0xFFF3F3F3, over: 0xFF0D0D0D, v2: true } }
        if self.v2 { return Skin { panel: 0xFCFFFFFF, edge: 0x1C000000, ink: 0xFF0D0D0D, soft: 0xFF6E6E73, bubble: 0xFFF1F1F2, field: 0xFFF6F6F7, rim: 0xFFE3E3E6, chip: 0xFF0D0D0D, lead: 0xFF0D0D0D, over: 0xFFFFFFFF, v2: true } }
        if self.glass && self.dark { Skin { panel: 0x8C16161A, edge: 0x00FFFFFF, ink: 0xFFFFFFFF, soft: 0xFFD2D2D8, bubble: 0x38FFFFFF, field: 0xFF2B2B2E, rim: 0x50FFFFFF, chip: 0x60FFFFFF, lead: BLUE, over: 0xFFFFFFFF, v2: false } }
        else if self.glass { Skin { panel: 0x80FAFAFC, edge: 0x00000000, ink: 0xFF101012, soft: 0xFF3C3C42, bubble: 0x90FFFFFF, field: 0xFFFFFFFF, rim: 0x30000000, chip: 0xF0FFFFFF, lead: BLUE, over: 0xFFFFFFFF, v2: false } }
        else if self.dark { Skin { panel: 0xFA1E1E20, edge: 0x38FFFFFF, ink: 0xFFF5F5F7, soft: 0xFFA6A6AC, bubble: 0xFF38383B, field: 0xFF2B2B2E, rim: 0xFF48484C, chip: 0xFF5A5A5F, lead: BLUE, over: 0xFFFFFFFF, v2: false } }
        else { Skin { panel: 0xFAF6F6F8, edge: 0x30000000, ink: 0xFF1D1D1F, soft: 0xFF66666B, bubble: 0xFFE6E6EA, field: 0xFFFFFFFF, rim: 0xFFD2D2D7, chip: 0xFFFFFFFF, lead: BLUE, over: 0xFFFFFFFF, v2: false } }
    }
    pub fn field_colors(&self) -> [u32; 3] { let s = self.skin(); [s.field, s.ink, s.soft] }
    /// The card below the cloud. It has no height while it is closed.
    pub fn card(&self) -> [f32; 4] { [PAD, PAD + TOP, W, (FULL - TOP) * self.open] }
    pub const ROUND: f32 = 22.0;
    /// Where the text field sits.
    pub fn field(&self, lines: isize) -> [f32; 4] { let h = if lines > 1 { 38.0 } else { 20.0 }; [PAD + 30.0, PAD + FULL - 158.0 - h / 2.0, W - 142.0, h] }
    /// Adds a message, or more text to the last one.
    pub fn say(&mut self, who: Who, t: &str, more: bool) {
        match self.says.last_mut() { Some(l) if more && l.0 == who => l.1 += t, _ => self.says.push((who, t.into())) }
        if self.says.len() > 300 { self.says.drain(..100); self.sizes.clear(); }
        self.scroll = 0.0;
    }
    pub fn at(&self, x: f32, y: f32) -> Option<Act> { self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).map(|h| h.1) }
    /// Places where the mouse can take the window and move it: the pill, and the upper rim of the card.
    pub fn grip(&self, x: f32, y: f32) -> bool {
        let c = self.card();
        self.at(x, y).is_none() && (inside(self.pill, x, y) || c[3] > 40.0 && inside([c[0], c[1], c[2], 34.0], x, y))
    }
    /// The message under a point, to copy it.
    pub fn message(&self, x: f32, y: f32) -> Option<&str> {
        if self.open < 1.0 || !inside(self.chat(), x, y) { return None }
        let mut b = self.bottom();
        for (i, (_, h, _)) in self.sizes.iter().enumerate().rev() { b -= h + 10.0; if y >= b && y < b + h { return self.says.get(i).map(|m| m.1.as_str()) } }
        None
    }
    fn chat(&self) -> [f32; 4] { [PAD, PAD + TOP + 40.0, W, FULL - TOP - 40.0 - if self.login { 242.0 } else { 194.0 }] }
    fn bottom(&self) -> f32 { let c = self.chat(); c[1] + c[3] + self.scroll }
    pub fn scroll_by(&mut self, d: f32) {
        let all: f32 = self.sizes.iter().map(|s| s.1 + 10.0).sum();
        self.scroll = (self.scroll + d).clamp(0.0, (all - self.chat()[3]).max(0.0));
    }
    /// The few words in the pill.
    pub fn status(&self) -> String {
        if !self.flash.is_empty() { return self.flash.clone() }
        let fixed = match self.hot {
            Some(Act::Close) => concat!("", name!(), " beenden"),
            Some(Act::Minimize) => "In die Taskleiste legen",
            Some(Act::Fold) => if self.open < 0.5 { "Fenster öffnen" } else { "Fenster schliessen" },
            Some(Act::Mic) => if self.mic == Mic::Off { "Redemodus einschalten" } else { "Redemodus ausschalten" },
            Some(Act::Send) => "Abschicken (Enter)",
            Some(Act::Stop) if self.busy => "Alles stoppen (Esc Esc)",
            Some(Act::Stop) if self.mic != Mic::Off => "Redemodus beenden",
            Some(Act::Brain(0)) => "Claude antwortet, über dein Claude Code",
            Some(Act::Brain(1)) => "OpenAI antwortet, mit deinem API-Key",
            Some(Act::Brain(2)) => "Gemini antwortet, dein Ton geht an Google",
            Some(Act::Brain(3)) => "OpenRouter antwortet, mit deinem API-Key",
            Some(Act::Brain(_)) => "Ein Modell auf deinem PC antwortet",
            Some(Act::Model) => "Modell wählen",
            Some(Act::Lang) => "Sprache wechseln",
            _ if self.modeling => "Der Name steht beim Anbieter",
            Some(Act::Key) => "API-Key ändern oder löschen",
            Some(Act::Credit) => "Geschätztes Guthaben bei Google",
            Some(Act::Bill) => "Zeigt den genauen Stand bei Google",
            _ if self.crediting => "Nur eine Schätzung aus dem Verbrauch hier",
            Some(Act::Access(false)) => "Fragt vor jedem neuen Programm",
            Some(Act::Access(true)) => "Bedient alles ohne Frage, ausser Gesperrtes",
            Some(Act::Voice) => if self.voice { "Antworten nicht mehr vorlesen" } else { "Antworten vorlesen" },
            Some(Act::Speed(0)) => "Am schnellsten, für einfache Sachen",
            Some(Act::Speed(1)) => "Schnell und klug, für fast alles",
            Some(Act::Speed(_)) => "Langsamer, für schwierige Aufgaben",
            _ if self.keying => "Der Key bleibt geschützt auf diesem PC",
            _ if self.told == 3 => "Frage an dich",
            _ if self.told == 2 => "Du bist dran",
            _ if self.login => "Bitte bei Claude anmelden",
            _ if self.linking => "Verbindet …",
            _ if self.subs && !self.busy => "Übersetzt live · Ton und Bild gehen an Google",
            _ if self.watch && !self.steer && self.told != 1 => "Schaut zu · Dauerauftrag läuft",
            _ if self.gemini && self.talking => "Gemini spricht",
            _ if self.gemini && self.busy => "Gemini arbeitet",
            _ if self.gemini && self.mic == Mic::On => "Gemini hört zu",
            _ if self.talking => "Spricht",
            _ if self.busy => "Arbeitet",
            _ if self.mic == Mic::Muted => "Mikrofon stumm",
            _ if self.mic == Mic::On => "Hört zu",
            _ => "Bereit",
        };
        t(fixed).into()
    }
    /// Everything except the cloud and its pill, which move all the time.
    pub fn paint(&mut self, d: &mut Dib, k: f32) {
        let (s, o, card) = (self.skin(), self.open, self.card());
        self.hits.clear();
        let c = d.canvas();
        c.clear(0);
        c.zoom(k);
        let round = if s.v2 { 30.0 } else { Self::ROUND };
        if card[3] > 2.0 * round {
            c.replace(s.panel, card, round);
            c.frame(s.edge, [card[0] + 0.5, card[1] + 0.5, W - 1.0, card[3] - 1.0], round, 1.0);
        }
        if o >= 1.0 {
            self.corner(&c, &s);
            self.messages(&c, &s);
            self.composer(&c, &s);
        } else if o <= 0.0 { self.captions(&c); }
        let (pill, stop) = pill_at(&c, PAD + W / 2.0, PAD, &self.status());
        self.pill = pill;
        self.hits.push(([PAD + W / 2.0 - 27.0, PAD - 2.0, 54.0, 50.0], Act::Fold));
        self.hits.push((stop, Act::Stop));
    }
    /// What was heard and what is answered, in big bubbles below the pill, while the card is closed.
    fn captions(&self, c: &Canvas) {
        let mut y = PAD + TOP + 6.0;
        let bubble = |y: f32, back: u32, ink: u32, size: f32, t: &str| {
            let (w, h) = c.text(0, [0.0, 0.0, W - 44.0, 900.0], size, false, t);
            let b = [PAD + (W - w - 40.0) / 2.0, y, w + 40.0, h + 22.0];
            c.fill(back, b, (b[3] / 2.0).min(26.0));
            c.text(ink, [b[0] + 20.0, b[1] + 10.0, w + 6.0, h + 4.0], size, false, t);
            b[3] + 8.0
        };
        let (back, ink) = if self.v2 { (0xE8FFFFFF, 0xFF0D0D0D) } else { (PILL, PILL_INK) };
        if !self.live.trim().is_empty() { y += bubble(y, back, ink, 14.0, &tail(&self.live, 130)); }
        if let (true, Some((who, t))) = (self.cap, self.says.last()) {
            if *who != Who::User && !t.trim().is_empty() && t.trim() != "." { bubble(y, 0xF4000000, 0xFFFFFFFF, 15.5, &format!("{}{}", tail(t, 190), if self.busy && *who == Who::Claude { " ●" } else { "" })); }
        }
    }
    /// Small buttons in the corner of the card.
    fn corner(&mut self, c: &Canvas, s: &Skin) {
        for (i, a) in [Act::Close, Act::Minimize].into_iter().enumerate() {
            let (x, y) = (PAD + W - 26.0 - i as f32 * 28.0, PAD + TOP + 22.0);
            if self.hot == Some(a) { c.disc(s.bubble, x, y, 12.0); }
            let ink = if self.hot == Some(a) { s.ink } else { s.soft };
            if a == Act::Close { c.strokes(ink, 1.5, &[[x - 4.0, y - 4.0], [x + 4.0, y + 4.0]]); c.strokes(ink, 1.5, &[[x + 4.0, y - 4.0], [x - 4.0, y + 4.0]]); }
            else { c.strokes(ink, 1.5, &[[x - 4.5, y], [x + 4.5, y]]); }
            self.hits.push(([x - 13.0, y - 13.0, 26.0, 26.0], a));
        }
        c.text(if s.v2 { s.ink } else { s.soft }, [if s.v2 { PAD + 24.0 } else { PAD + 20.0 }, PAD + TOP + 13.0, 200.0, 22.0], 12.5, true, concat!("", name!(), ""));
        // The language of the window: a click takes the next one.
        let b = [PAD + W - 26.0 - 2.0 * 28.0 - 22.0, PAD + TOP + 11.0, 34.0, 22.0];
        s.button(c, b, self.hot == Some(Act::Lang), 11.0);
        middle(c, s.ink, b, 11.0, true, crate::lang::CODES[crate::lang::now()]);
        self.hits.push((b, Act::Lang));
    }
    fn tint(&self) -> usize { if self.mic == Mic::Muted { 2 } else { self.gemini as usize } }
    /// How much color the cloud should have right now.
    pub fn wanted(&self, level: f32) -> f32 {
        if self.busy || self.talking { 1.0 } else if self.mic == Mic::On { (0.25 + level * 2.5).min(1.0) } else { 0.12 }
    }
    pub fn paint_orb(&self, d: &mut Dib, k: f32, t: f32) {
        let c = d.canvas();
        c.zoom(k);
        badge(&c, PAD + W / 2.0, PAD, &self.status(), self.tint(), self.lively, t, self.busy && self.told < 2, self.birth, self.v2);
    }
    fn empty(&self) -> bool { self.open >= 1.0 && !self.keying && !self.crediting && !self.modeling && self.live.is_empty() && self.says.iter().all(|m| m.0 == Who::Note) }
    fn round(&mut self, c: &Canvas, s: &Skin, x: f32, y: f32, act: Act) {
        let r = 16.0;
        let hot = self.hot == Some(act);
        let on = match act { Act::Send => Some(s.lead), Act::Stop => Some(if s.v2 { s.lead } else { 0xFF000000 }), Act::Mic if self.mic == Mic::On => Some(s.lead), Act::Mic if self.mic == Mic::Muted => Some(0xFF76767C), _ => None };
        // In the plain look a button that is off is only its sign.
        if on.is_some() || !s.v2 { c.disc(on.unwrap_or(s.bubble), x, y, r); }
        if hot { c.disc(if self.dark != (s.v2 && on.is_some()) { 0x24FFFFFF } else { 0x18000000 }, x, y, r); }
        let ink = match on { Some(c) if c == s.lead => s.over, Some(_) => 0xFFFFFFFF, None => s.ink };
        match act {
            Act::Send => { c.strokes(ink, 2.2, &[[x, y + 6.0], [x, y - 6.0]]); c.strokes(ink, 2.2, &[[x - 5.0, y - 1.0], [x, y - 6.0], [x + 5.0, y - 1.0]]); }
            Act::Stop => c.fill(ink, [x - 5.0, y - 5.0, 10.0, 10.0], 2.0),
            _ => {
                c.fill(ink, [x - 3.0, y - 8.5, 6.0, 10.5], 3.0);
                c.arc(ink, 1.6, x, y - 1.5, 5.8, 0.0, 180.0);
                c.strokes(ink, 1.6, &[[x, y + 4.6], [x, y + 7.8]]);
                if self.mic == Mic::Muted { c.strokes(ink, 1.8, &[[x - 7.0, y - 7.0], [x + 7.0, y + 7.0]]); }
            }
        }
        self.hits.push(([x - r - 2.0, y - r - 2.0, 2.0 * r + 4.0, 2.0 * r + 4.0], act));
    }
    /// Asks for the key. It is typed into the field below.
    fn key_card(&mut self, c: &Canvas, s: &Skin) {
        let who = if self.brain == 2 { "Gemini Live" } else { BRAINS[self.brain.min(4)] };
        middle(c, s.ink, [PAD, PAD + 136.0, W, 30.0], 20.0, true, &t("{} einrichten").replace("{}", who));
        let text = if self.brain == 2 { t("Füg unten deinen API-Key von Google ein und drück Enter. Er wird verschlüsselt gespeichert, nur für dich auf diesem PC.\n\nMit Gemini gehen deine Stimme, deine Texte und Bilder vom Bildschirm an Google. Dort gelten Googles Regeln, Grenzen und Preise.").to_string() }
            else { t("Füg unten deinen API-Key von {} ein und drück Enter. Er wird verschlüsselt gespeichert, nur für dich auf diesem PC.\n\nDeine Texte und Bilder vom Bildschirm gehen dann an {}. Dort gelten dessen Regeln, Grenzen und Preise.").replace("{}", who) };
        c.text(s.soft, [PAD + 44.0, PAD + 176.0, W - 88.0, 150.0], 13.0, false, &text);
        let mut all = vec![(t("Key beim Anbieter holen"), Act::KeyPage)];
        if self.has_key { all.push((t("Gespeicherten Key löschen"), Act::KeyDrop)); }
        all.push((t("Abbrechen"), Act::KeyEnd));
        for (i, (name, a)) in all.into_iter().enumerate() {
            let b = [PAD + 80.0, PAD + 326.0 + i as f32 * 44.0, W - 160.0, 36.0];
            s.button(c, b, self.hot == Some(a), 18.0);
            middle(c, s.ink, b, 13.0, false, name);
            self.hits.push((b, a));
        }
    }
    /// Asks for the model of OpenAI, OpenRouter or the local server. It is typed into the field below.
    fn model_card(&mut self, c: &Canvas, s: &Skin) {
        let local = self.brain == 4;
        middle(c, s.ink, [PAD, PAD + 136.0, W, 30.0], 20.0, true, &t("Modell für {}").replace("{}", BRAINS[self.brain.min(4)]));
        middle(c, s.ink, [PAD + 30.0, PAD + 176.0, W - 60.0, 30.0], 17.0, true, if self.model.is_empty() { t("noch keines gewählt") } else { &self.model });
        let text = if local { t("Schreib unten den Namen eines Modells, das auf deinem PC läuft, und drück Enter. Es muss Bilder sehen und Werkzeuge benutzen können.\n\nErwartet wird ein Server wie Ollama oder LM Studio. Läuft er an einer anderen Adresse, schreib stattdessen die Adresse, zum Beispiel http://localhost:1234/v1. Mit einem lokalen Modell verlässt nichts deinen PC.") }
            else { t("Schreib unten den Namen des Modells genau so, wie ihn der Anbieter nennt, und drück Enter. Das Modell muss Bilder sehen und Werkzeuge benutzen können.\n\nWie gut die Klicks treffen, hängt stark vom Modell ab.") };
        c.text(s.soft, [PAD + 44.0, PAD + 216.0, W - 88.0, 150.0], 13.0, false, text);
        for (i, (name, a)) in [(t("Modelle ansehen"), Act::ModelPage), (t("Fertig"), Act::ModelEnd)].into_iter().enumerate() {
            let b = [PAD + 80.0, PAD + 370.0 + i as f32 * 44.0, W - 160.0, 36.0];
            s.button(c, b, self.hot == Some(a), 18.0);
            middle(c, s.ink, b, 13.0, false, name);
            self.hits.push((b, a));
        }
    }
    /// Shows about how much credit is left and asks for the loaded amount. It is typed into the field below.
    fn credit_card(&mut self, c: &Canvas, s: &Skin) {
        middle(c, s.ink, [PAD, PAD + 136.0, W, 30.0], 20.0, true, t("Guthaben bei Gemini"));
        middle(c, s.ink, [PAD, PAD + 176.0, W, 34.0], 24.0, true, &self.credit.map_or(t("noch nicht eingetragen").into(), euros));
        let text = t(concat!("Google verrät einem Programm das Guthaben nicht. Schreib darum unten dein Guthaben in US-Dollar, zum Beispiel 16.74, und drück Enter. ", name!(), " zählt ab dann mit, was es selbst bei Gemini verbraucht.\n\nDas ist eine Schätzung. Was andere Programme mit demselben Key verbrauchen, zählt nicht mit. Den genauen Stand zeigt nur Google."));
        c.text(s.soft, [PAD + 44.0, PAD + 222.0, W - 88.0, 140.0], 13.0, false, text);
        for (i, (name, a)) in [(t("Genauen Stand bei Google ansehen"), Act::Bill), (t("Fertig"), Act::CreditEnd)].into_iter().enumerate() {
            let b = [PAD + 80.0, PAD + 370.0 + i as f32 * 44.0, W - 160.0, 36.0];
            s.button(c, b, self.hot == Some(a), 18.0);
            middle(c, s.ink, b, 13.0, false, name);
            self.hits.push((b, a));
        }
    }
    fn messages(&mut self, c: &Canvas, s: &Skin) {
        let r = self.chat();
        if self.keying { return self.key_card(c, s) }
        if self.crediting { return self.credit_card(c, s) }
        if self.modeling { return self.model_card(c, s) }
        if self.empty() {
            middle(c, s.ink, [PAD, PAD + 190.0, W, 30.0], 21.0, true, t("Was soll ich machen?"));
            middle(c, s.soft, [PAD, PAD + 222.0, W, 22.0], 13.0, false, t("Schreib es, oder klick aufs Mikrofon und rede los."));
            for (i, idea) in IDEAS.iter().enumerate() {
                let b = [PAD + 50.0, PAD + 282.0 + i as f32 * 44.0, W - 100.0, 36.0];
                s.button(c, b, self.hot == Some(Act::Idea(i)), 18.0);
                middle(c, s.ink, b, 13.0, false, t(idea));
                self.hits.push((b, Act::Idea(i)));
            }
            if !self.login { 
                let own = t("{} sieht deinen Hauptbildschirm.\nSchliess vorher, was privat ist.").replace("{}", BRAINS[self.brain.min(4)]);
                let t = self.says.last().map_or(own.as_str(), |m| m.1.as_str());
                for (i, l) in t.lines().enumerate() { if l.chars().count() < 62 { middle(c, s.soft, [PAD, PAD + 424.0 + i as f32 * 17.0, W, 18.0], 12.0, false, l) } else { c.text(s.soft, [PAD + 24.0, PAD + 424.0, W - 48.0, 60.0], 12.0, false, l); } }
            }
            return
        }
        // Measure only what changed.
        self.sizes.truncate(self.says.len());
        for (i, (who, t)) in self.says.iter().enumerate() {
            if self.sizes.get(i).is_some_and(|z| z.0 == t.len()) { continue }
            let (w, h) = if *who == Who::Note { c.text(0, [0.0, 0.0, W - 80.0, 4000.0], 12.0, false, t) } else { c.text(0, [0.0, 0.0, W - 120.0, 9000.0], 14.0, false, t) };
            let z = (t.len(), h + if *who == Who::Note { 2.0 } else { 16.0 }, w);
            if i < self.sizes.len() { self.sizes[i] = z } else { self.sizes.push(z) }
        }
        c.clip(Some(r));
        let mut b = self.bottom();
        if !self.live.is_empty() {
            let (w, h) = c.text(0, [0.0, 0.0, W - 120.0, 900.0], 14.0, false, &self.live);
            b -= h + 26.0;
            c.fill(if s.v2 { alpha(s.bubble, 0.6) } else { alpha(BLUE, 0.35) }, [PAD + W - 18.0 - w - 24.0, b, w + 24.0, h + 16.0], 16.0);
            c.text(s.ink, [PAD + W - 18.0 - w - 12.0, b + 8.0, w + 4.0, h + 4.0], 14.0, false, &self.live);
        }
        for ((who, t), (_, h, w)) in self.says.iter().zip(&self.sizes).rev() {
            b -= h + 10.0;
            if b > r[1] + r[3] { continue }
            if b + h < r[1] { break }
            match who {
                Who::Note => { c.text(s.soft, [PAD + (W - w) / 2.0, b, w + 4.0, h + 4.0], 12.0, false, t); }
                _ => {
                    let x = if *who == Who::User { PAD + W - 18.0 - w - 24.0 } else { PAD + 18.0 };
                    // In the plain look only the user's words sit in a bubble. The answers are plain text.
                    if s.v2 { if *who == Who::User { c.fill(s.bubble, [x, b, w + 24.0, *h], 18.0f32.min(h / 2.0)); } }
                    else { c.fill(if *who == Who::User { BLUE } else { s.bubble }, [x, b, w + 24.0, *h], 16.0f32.min(h / 2.0)); }
                    c.text(if *who == Who::User && !s.v2 { 0xFFFFFFFF } else { s.ink }, [x + if s.v2 && *who != Who::User { 6.0 } else { 12.0 }, b + 8.0, w + 4.0, h - 6.0], 14.0, false, t);
                }
            }
        }
        c.clip(None);
    }
    fn composer(&mut self, c: &Canvas, s: &Skin) {
        let y = PAD + FULL - 184.0;
        if self.login {
            let b = [PAD + 16.0, y - 46.0, W - 32.0, 36.0];
            c.fill(s.lead, b, if s.v2 { 18.0 } else { 10.0 });
            middle(c, s.over, b, 14.0, true, t("Bei Claude anmelden"));
            self.hits.push((b, Act::Login));
        }
        c.fill(s.field, [PAD + 16.0, y, W - 32.0, 52.0], 26.0);
        if !s.v2 { c.frame(s.rim, [PAD + 16.0, y, W - 32.0, 52.0], 26.0, 1.0); }
        self.round(c, s, PAD + W - 42.0, y + 26.0, if self.busy { Act::Stop } else { Act::Send });
        self.round(c, s, PAD + W - 80.0, y + 26.0, Act::Mic);
        // Who answers: one switch with five places over the whole width.
        let (x, y, w) = (PAD + 16.0, PAD + FULL - 118.0, (W - 32.0) / 5.0);
        s.bed(c, [x, y, w * 5.0, 30.0]);
        for (i, name) in BRAINS.into_iter().enumerate() {
            let (b, on, a) = ([x + i as f32 * w, y, w, 30.0], self.brain == i, Act::Brain(i));
            let ink = if on { s.chosen(c, b, false) } else if self.hot == Some(a) { s.ink } else { s.soft };
            middle(c, ink, b, 12.0, on, name);
            self.hits.push((b, a));
        }
        // Claude's speed, as one switch with three places. Gemini has only one, so there it says where the sound goes.
        // Whether a question comes before each new program is used.
        let (x, y, w) = (PAD + 16.0, PAD + FULL - 46.0, 126.0);
        s.bed(c, [x, y, w * 2.0, 30.0]);
        for (i, name) in [t("Erst fragen"), t("Vollzugriff")].into_iter().enumerate() {
            let (b, on, a) = ([x + i as f32 * w, y, w, 30.0], self.full == (i == 1), Act::Access(i == 1));
            let ink = if on { s.chosen(c, b, i == 1) } else if self.hot == Some(a) { s.ink } else { s.soft };
            middle(c, ink, b, 12.5, on, name);
            self.hits.push((b, a));
        }
        // Reading aloud, to the right of it.
        let (vx, vy) = (PAD + W - 16.0, y);
        c.fill(if self.voice { if s.v2 { s.lead } else { 0xFF2FB350 } } else { if self.dark { 0xFF5A5A5F } else { 0xFFB9B9BF } }, [vx - 40.0, vy + 4.0, 38.0, 22.0], 11.0);
        c.disc(if s.v2 && self.voice { s.over } else { 0xFFFFFFFF }, if self.voice { vx - 13.0 } else { vx - 29.0 }, vy + 15.0, 9.0);
        let tw = c.text(0, [0.0, 0.0, 200.0, 40.0], 12.5, false, t("Vorlesen")).0;
        c.text(s.ink, [vx - 48.0 - tw, vy + 6.0, tw + 6.0, 20.0], 12.5, false, t("Vorlesen"));
        self.hits.push(([vx - 48.0 - tw, vy, tw + 48.0, 30.0], Act::Voice));
        // The row between: what belongs to the chosen brain.
        let (x, y, w) = (PAD + 16.0, PAD + FULL - 82.0, 84.0);
        let button = |me: &mut View, b: [f32; 4], a: Act, name: &str| {
            s.button(c, b, me.hot == Some(a), 9.0);
            let mut shown: String = name.into();
            while shown.chars().count() > 4 && c.text(0, [0.0, 0.0, 900.0, 40.0], 12.5, false, &shown).0 > b[2] - 14.0 { shown = shown.chars().take(shown.chars().count() - 2).collect::<String>() + "…"; }
            middle(c, s.ink, b, 12.5, false, &shown);
            me.hits.push((b, a));
        };
        match self.brain {
            0 => {
                // Claude's speed, as one switch with three places.
                s.bed(c, [x, y, w * 3.0, 30.0]);
                for (i, name) in SPEEDS.iter().enumerate() {
                    let b = [x + i as f32 * w, y, w, 30.0];
                    let ink = if self.speed == i { s.chosen(c, b, false) } else if self.hot == Some(Act::Speed(i)) { s.ink } else { s.soft };
                    middle(c, ink, b, 12.5, self.speed == i, t(name));
                    self.hits.push((b, Act::Speed(i)));
                }
            }
            2 => {
                c.text(s.soft, [x + 4.0, y + 6.0, 200.0, 20.0], 12.0, false, t("Ton und Bild gehen an Google"));
                let credit = self.credit.map_or(t("Guthaben").to_string(), euros);
                button(self, [PAD + W - 16.0 - 92.0 - 8.0 - 106.0, y, 106.0, 30.0], Act::Credit, &credit);
                button(self, [PAD + W - 16.0 - 92.0, y, 92.0, 30.0], Act::Key, "API-Key");
            }
            b => {
                let model = if self.model.is_empty() { t("Modell wählen").to_string() } else { self.model.clone() };
                let wide = if b == 4 { W - 32.0 } else { W - 32.0 - 100.0 };
                button(self, [x, y, wide, 30.0], Act::Model, &model);
                if b != 4 { button(self, [PAD + W - 16.0 - 92.0, y, 92.0, 30.0], Act::Key, "API-Key"); }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_button_answers_where_it_is_drawn() {
        let size = || Dib::new((W + 2.0 * PAD) as i32, (FULL + 2.0 * PAD) as i32).unwrap();
        for v2 in [false, true] { for (open, busy, login) in [(1.0, false, false), (1.0, true, false), (1.0, false, true), (0.0, false, false), (0.0, true, false)] {
            let mut v = View { open, busy, login, v2, birth: 1.0, ..View::default() };
            if busy { v.say(Who::User, "Hallo", false); }
            v.paint(&mut size(), 1.0);
            // The cloud opens and closes the card, and the pill always has its stop button.
            let mut want = vec![Act::Fold, Act::Stop];
            if open == 1.0 { want.extend([Act::Access(false), Act::Access(true), Act::Close, Act::Minimize, Act::Mic, Act::Speed(0), Act::Speed(1), Act::Speed(2), Act::Voice]); }
            if open == 1.0 && !busy { want.extend([Act::Send, Act::Idea(0), Act::Idea(1), Act::Idea(2)]); }
            if login { want.push(Act::Login); }
            for a in want {
                let r = v.hits.iter().find(|h| h.1 == a).unwrap_or_else(|| panic!("{a:?} is missing")).0;
                for (x, y) in [(0.5, 0.5), (0.15, 0.2), (0.85, 0.8)] { assert_eq!(v.at(r[0] + r[2] * x, r[1] + r[3] * y), Some(a), "open {open} busy {busy}"); }
            }
            // The pill moves the window, the buttons do not.
            assert!(v.grip(v.pill[0] + 8.0, v.pill[1] + 14.0) && !v.grip(v.pill[0] + v.pill[2] - 14.0, v.pill[1] + 14.0));
            assert_eq!(v.grip(PAD + 60.0, PAD + TOP + 12.0), open == 1.0);
            if open == 0.0 { assert!(v.hits.len() == 2, "a closed card has no buttons"); }
        } }
        for keying in [false, true] {
            let mut v = View { open: 1.0, gemini: true, brain: 2, keying, has_key: true, ..View::default() };
            v.paint(&mut size(), 1.0);
            let mut want = vec![Act::Brain(0), Act::Brain(1), Act::Brain(2), Act::Brain(3), Act::Brain(4), Act::Lang, Act::Key, Act::Voice, Act::Send, Act::Mic];
            if !keying { want.push(Act::Credit); }
            want.extend(if keying { vec![Act::KeyPage, Act::KeyDrop, Act::KeyEnd] } else { vec![Act::Idea(0)] });
            for a in want { let r = v.hits.iter().find(|h| h.1 == a).unwrap_or_else(|| panic!("{a:?} is missing")).0; assert_eq!(v.at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(a)); }
            assert!(!v.hits.iter().any(|h| matches!(h.1, Act::Speed(_))));
        }
    }
    #[test]
    fn other_makers_have_model_and_key() {
        let size = || Dib::new((W + 2.0 * PAD) as i32, (FULL + 2.0 * PAD) as i32).unwrap();
        for (brain, modeling) in [(1, false), (3, false), (4, false), (1, true), (4, true)] {
            let mut v = View { open: 1.0, brain, modeling, ..View::default() };
            v.paint(&mut size(), 1.0);
            let mut want = vec![Act::Model, Act::Voice, Act::Access(true), Act::Brain(brain)];
            if brain != 4 { want.push(Act::Key); }
            if modeling { want.extend([Act::ModelPage, Act::ModelEnd]); }
            for a in want { let r = v.hits.iter().find(|h| h.1 == a).unwrap_or_else(|| panic!("{a:?} is missing for {brain}")).0; assert_eq!(v.at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(a)); }
            assert!(!v.hits.iter().any(|h| matches!(h.1, Act::Speed(_) | Act::Credit)) && (brain != 4 || !v.hits.iter().any(|h| h.1 == Act::Key)));
        }
    }
    #[test]
    fn long_answers_show_their_end() {
        assert_eq!(tail("kurz", 20), "kurz");
        assert_eq!(tail("eins zwei drei vier", 9), "…vier");
        assert_eq!(tail("eins zwei drei vier", 10), "…drei vier");
    }
    /// Draws the window in several states: DEEPDIVE_LOOKS=folder
    #[test]
    #[ignore]
    fn draws_all_states() {
        let Ok(dir) = std::env::var("DEEPDIVE_LOOKS") else { return };
        let k = 1.5;
        let base = |dark| View { dark, open: 1.0, speed: 1, birth: 1.0, lively: 0.12, ..View::default() };
        let mut talk = base(true);
        talk.says = vec![(Who::Note, "Redemodus an. Rede einfach los.".into()), (Who::User, "Okay".into()), (Who::Claude, "Alles klar. Sag mir, was ich machen soll.".into()), (Who::User, "Öffne bitte den Editor und schreib ein kurzes Gedicht über den Schnee.".into()), (Who::Claude, "Mach ich. Der Editor ist offen, und das Gedicht steht drin:\nLeise fällt der Schnee,\ndeckt die Felder zu.".into())];
        talk.live = "Und jetzt speicher".into();
        (talk.busy, talk.mic, talk.voice, talk.lively) = (true, Mic::On, true, 1.0);
        let mut light = base(false);
        light.says = talk.says.clone();
        light.hot = Some(Act::Fold);
        light.login = true;
        let bar = |dark, busy, mic, live: &str| View { dark, busy, mic, live: live.into(), birth: 1.0, lively: if busy { 1.0 } else { 0.3 }, cap: true, says: vec![(Who::Claude, "Der Editor ist offen, und das Gedicht steht drin. Soll ich es noch speichern?".into())], ..View::default() };
        // Glass on a made-up desk: bright stripes, dark stripes and a page of text.
        for (name, dark, busy_back) in [("glas_dunkel", true, 0), ("glas_hell", false, 0), ("glas_dunkel_weiss", true, 1), ("glas_hell_schwarz", false, 2)] { for open in [1.0, 0.0] {
            let (w, h) = (((W + 2.0 * PAD) * k) as i32, ((FULL + 2.0 * PAD) * k) as i32);
            let mut back = Dib::new(w, h).unwrap();
            let c = back.canvas();
            c.clear([0xFF3A6EA5, 0xFFFFFFFF, 0xFF050507][busy_back]);
            if busy_back == 0 { for i in 0..14 { c.line([0xFFFF6B4A, 0xFFFFD166, 0xFF1B9E77, 0xFF7B4DE0][i % 4], [i as f32 * 110.0 - 300.0, 0.0], [i as f32 * 110.0, h as f32], 38.0, false); } }
            for i in 0..34 { c.text([0xFFFFFFFF, 0xFF202020, 0xFFE0E0E0][busy_back], [10.0, i as f32 * 30.0, 900.0, 30.0], 18.0, false, "Hinter dem Glas steht Text, damit man die Brechung sieht 0123456789"); }
            drop(c);
            let mut v = View { dark, glass: true, open, speed: 1, says: talk.says.clone(), mic: Mic::On, birth: 1.0, lively: 0.6, cap: true, ..View::default() };
            let (mut still, mut out) = (Dib::new(w, h).unwrap(), Dib::new(w, h).unwrap());
            v.paint(&mut still, k);
            let mut g = crate::glass::Glass::new(w, h).unwrap();
            g.picture().copy_from_slice(back.bytes());
            let t = std::time::Instant::now();
            let card = v.card().map(|x| x * k);
            g.form(card[0], card[1], card[2], card[3].max(1.0), View::ROUND * k, k);
            let t1 = t.elapsed();
            g.soften(h as usize, dark);
            g.ready = true;
            let t2 = t.elapsed();
            if open > 0.0 { g.under(still.bytes(), out.bytes_mut()); } else { out.bytes_mut().copy_from_slice(still.bytes()); }
            println!("{name}: form {t1:?}, soften {:?}, compose {:?}", t2 - t1, t.elapsed() - t2);
            v.paint_orb(&mut out, k, 0.25);
            for (p, b) in out.bytes_mut().chunks_exact_mut(4).zip(back.bytes().chunks_exact(4)) { for i in 0..3 { p[i] = (p[i] as u32 + b[i] as u32 * (255 - p[3] as u32) / 255).min(255) as u8; } }
            std::fs::write(format!("{dir}/{name}_{open}.jpg"), out.jpeg().unwrap()).unwrap();
        } }
        for (name, mut v) in [("leer_dunkel", base(true)), ("leer_hell", base(false)), ("reden", talk), ("hell", light), ("gemini_key", View { gemini: true, brain: 2, keying: true, has_key: true, ..base(true) }), ("gemini", View { gemini: true, brain: 2, mic: Mic::On, voice: true, ..base(true) }), ("guthaben", View { gemini: true, brain: 2, has_key: true, credit: Some(11.4), ..base(true) }), ("guthaben_karte", View { gemini: true, brain: 2, has_key: true, crediting: true, credit: Some(11.4), ..base(false) }), ("openai", View { brain: 1, has_key: true, model: "gpt-5.5".into(), ..base(true) }), ("openai_key", View { brain: 1, keying: true, ..base(false) }), ("openrouter_modell", View { brain: 3, modeling: true, model: "anthropic/claude-sonnet-5.6-with-a-very-long-name".into(), ..base(true) }), ("local", View { brain: 4, ..base(false) }), ("local_modell", View { brain: 4, modeling: true, ..base(true) }), ("guthaben_leer", View { gemini: true, brain: 2, has_key: true, crediting: true, ..base(true) }), ("leiste", bar(true, false, Mic::On, "")), ("leiste_hell", bar(false, true, Mic::On, "Fahr geradeaus und dann beim Baum nach links und halte dann bitte an"))] {
            for v2 in [false, true] {
                v.v2 = v2;
                let mut d = Dib::new(((W + 2.0 * PAD) * k) as i32, ((FULL + 2.0 * PAD) * k) as i32).unwrap();
                let t = std::time::Instant::now();
                v.paint(&mut d, k);
                v.paint_orb(&mut d, k, 0.25);
                println!("{name}: {} ms", t.elapsed().as_millis());
                // On a blue-gray desk, because the picture itself is transparent.
                for p in d.bytes_mut().chunks_exact_mut(4) { for (i, bg) in [150u32, 120, 100].iter().enumerate() { p[i] = (p[i] as u32 + bg * (255 - p[3] as u32) / 255).min(255) as u8; } }
                std::fs::write(format!("{dir}/{name}{}.jpg", if v2 { "_v2" } else { "" }), d.jpeg().unwrap()).unwrap();
            }
        }
    }
}
