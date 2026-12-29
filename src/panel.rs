//! The small window for the user: type or dictate a task, watch, stop.
use crate::{agent::{self, Agent, Event}, chat::{self, Chat, Maker}, lang::t, gemini::{self, Gemini}, net, ffi::*, gfx::Dib, glass::Glass, guard, look::{self, Act, Mic, View, Who, PAD}, ui, voice::{self, Heard, Listener, Mouth}, watch, subs::{self, Subs}, win::*, R};
use std::{cell::{Cell, RefCell}, ptr::{null, null_mut}, sync::{atomic::{AtomicIsize, AtomicU32, AtomicUsize, Ordering::SeqCst}, Mutex}};

/// Model and effort of each speed, in the order of the switch in the window.
const SPEEDS: [(&str, &str); 3] = [("haiku", "low"), ("sonnet", "low"), ("opus", "medium")];

/// The field asks for the loaded amount instead of a task. The field's own window procedure reads it for the grey hint.
/// What the usual text field is asking for right now: 0 a task, 1 the credit, 2 the name of a model.
static ASKING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Who answers: Claude through Claude Code, or Gemini Live.
enum Brain { Claude(Agent), Gemini(Gemini), Chat(Chat) }
/// The places of the switch in the window: Claude, OpenAI, Gemini, OpenRouter, Local.
fn maker(brain: usize) -> Option<&'static Maker> { match brain { 1 => Some(&chat::OPENAI), 3 => Some(&chat::OPENROUTER), 4 => Some(&chat::LOCAL), _ => None } }
/// Whose key the card asks for.
fn key_of(brain: usize) -> &'static str { maker(brain).map_or("gemini", |m| m.id) }
fn chosen() -> std::path::PathBuf { beside("deepdive_brain.txt") }
fn beside(name: &str) -> std::path::PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).unwrap_or(name.into()) }
impl Brain {
    fn say(&mut self, t: &str) -> R<()> { match self { Brain::Claude(a) => a.say(t), Brain::Gemini(g) => { g.resume(); g.say(t) } Brain::Chat(c) => c.say(t) } }
    fn interrupt(&mut self) { match self { Brain::Claude(a) => a.interrupt(), Brain::Gemini(g) => g.stop(), Brain::Chat(c) => c.stop() } }
}

/// News from Claude carries the number of its start, because an ended one may still report after the next has begun.
enum Note { Agent(u32, Event), Voice(Heard) }

struct Panel {
    h: H, k: f32, view: View, still: Dib, frame: Dib, dirty: bool, dirty_glass: bool, redo: Cell<u8>, to: f32, flash: u64, tick: u32,
    glass: Option<Glass>, next: u64, away: bool, shown: u64, cost: [u64; 3],
    /// The text field is a real one, in a small window of its own that lies on top of the drawn one.
    host: H, input: H,
    mouth: Mouth, ears: Option<Listener>, unsaid: String, aloud: bool, watch: (u64, u64), woke: u64, sight: Vec<u8>, subs: Option<Subs>, cut: u64, agent: Option<Brain>, run: u32, hidden: bool, said: bool, halt: u64,
    /// The field for the key hides what is typed. `since` is when this Gemini was started, `alive` when it last did something.
    secret: H, since: u64, alive: u64,
    /// Whether the card was open before the tools took over, and until when the last answer stays on the screen.
    back: bool, cap: u64, front: H,
}
thread_local! { static P: RefCell<Option<Panel>> = const { RefCell::new(None) }; }
static EVENTS: Mutex<Vec<Note>> = Mutex::new(vec![]);
/// Field, ink and hint colors, for the messages of the text field.
static COLORS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
static BRUSH: AtomicUsize = AtomicUsize::new(0);
static EDIT: AtomicIsize = AtomicIsize::new(0);

fn bgr(c: u32) -> u32 { (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF }

/// Whether Windows shows programs in light colors.
fn light() -> bool {
    let (mut v, mut n) = ([0u16; 2], 4);
    let rc = unsafe { RegGetValueW(0x80000001u32 as i32 as isize, wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").as_ptr(), wide("AppsUseLightTheme").as_ptr(), 0x10, null_mut(), v.as_mut_ptr(), &mut n) };
    rc != 0 || v[0] != 0
}

impl Panel {
    fn note(&mut self, s: &str) { self.view.say(Who::Note, &crate::lang::say(s), false); self.dirty = true; }
    fn flash(&mut self, s: &str) { self.view.flash = crate::lang::say(s); self.flash = guard::now() + 1800; self.dirty = true; }
    fn busy(&mut self, on: bool) {
        if self.view.busy == on { return }
        self.view.busy = on;
        self.dirty = true;
        self.veil();
    }
    /// Keeps this window out of screen pictures while Claude works, and always when the glass has to see what is behind it.
    /// For a moment after a screenshot key the user gets it into the picture.
    fn veil(&self) {
        let on = self.view.busy || self.glass.is_some() && self.shown == 0;
        if !self.away { for h in [self.h, self.host] { unsafe { SetWindowDisplayAffinity(h, if on { 0x11 } else { 0 }) }; } }
    }
    /// Looks behind the window. A slow look is repeated less often, so that games keep their speed.
    fn look_behind(&mut self) {
        let Some(g) = &mut self.glass else { return };
        if self.shown != 0 || guard::now() < self.next { return }
        let t = std::time::Instant::now();
        let mut r = Rect::default();
        unsafe { GetWindowRect(self.h, &mut r) };
        if self.away { r.l = (screen().0 - self.still.w) / 2; }
        let k = self.k;
        let c = self.view.card().map(|v| v * k);
        // A closed card needs no glass.
        if c[3] < 60.0 * k { return }
        g.form(c[0], c[1], c[2], c[3], View::ROUND * k, k);
        let new = g.grab(r.l, r.t, (c[1] + c[3] + PAD * k) as i32, self.view.dark);
        if new { self.dirty_glass = true; }
        let us = t.elapsed().as_micros() as u64;
        self.cost = [self.cost[0] + 1, self.cost[1] + new as u64, self.cost[2] + us];
        self.next = guard::now() + (us / 1000 * 5).clamp(30, 400);
        if self.away && self.cost[0] % 100 == 0 { eprintln!("glass: {} looks, {} new, {} us each", self.cost[0], self.cost[1], self.cost[2] / self.cost[0]); }
    }
    fn theme(&mut self) {
        self.view.dark = !light();
        // The plain look is flat: no glass.
        self.glass = if self.view.v2 { None } else { self.glass.take().or_else(|| Glass::new(self.still.w, self.still.h).ok()) };
        self.view.glass = self.glass.is_some();
        self.veil();
        for (a, c) in COLORS.iter().zip(self.view.field_colors()) { a.store(bgr(c), SeqCst); }
        let old = BRUSH.swap(unsafe { CreateSolidBrush(COLORS[0].load(SeqCst)) } as usize, SeqCst);
        unsafe { DeleteObject(old as H); InvalidateRect(self.input, null(), 1); InvalidateRect(self.secret, null(), 1); }
        self.dirty = true;
    }
    /// Puts the text field where it belongs, or takes it away.
    fn place(&self) {
        unsafe {
            let mut r = Rect::default();
            GetWindowRect(self.h, &mut r);
            let on = self.view.open >= 1.0 && !self.hidden && IsIconic(self.h) == 0;
            let [x, y, w, h] = self.view.field(SendMessageW(self.input, 0xBA, 0, 0)).map(|v| (v * self.k) as i32);
            SetWindowPos(self.host, -1, r.l + x, r.t + y, w, h, if on { 0x150 } else { 0x90 });
            SetWindowPos(self.input, 0, 0, 0, w, h, 0x114);
            SetWindowPos(self.secret, 0, 0, 0, w, h, 0x114);
            ShowWindow(self.input, if self.view.keying { 0 } else { 4 });
            ShowWindow(self.secret, if self.view.keying { 4 } else { 0 });
        }
        self.redo.set(2);
    }
    fn typing(&self) -> H { if self.view.keying { self.secret } else { self.input } }
    fn paint(&mut self) {
        if self.dirty { self.view.paint(&mut self.still, self.k); self.dirty = false; }
        self.dirty_glass = false;
        let c = self.view.card().map(|v| v * self.k);
        match &mut self.glass {
            Some(g) if c[3] >= 60.0 * self.k => {
                g.form(c[0], c[1], c[2], c[3], View::ROUND * self.k, self.k);
                g.under(self.still.bytes(), self.frame.bytes_mut());
            }
            _ => self.frame.bytes_mut().copy_from_slice(self.still.bytes()),
        }
        self.view.paint_orb(&mut self.frame, self.k, (self.tick % 40) as f32 / 40.0);
        unsafe {
            GdiFlush();
            UpdateLayeredWindow(self.h, null_mut(), null(), &Point { x: self.frame.w, y: self.frame.h }, self.frame.dc, &Point::default(), 0, &[0, 0, 255, 1], 2);
        }
    }
    fn ours(&self, w: H) -> bool { w == self.h || w == self.host || unsafe { GetAncestor(w, 3) } == self.h }
    /// The uppermost normal window of another program, as the one that would come to the front if this window went away.
    fn below(&self) -> H {
        let mut w = unsafe { GetTopWindow(null_mut()) };
        while !w.is_null() {
            let plain = unsafe { IsWindowVisible(w) != 0 && IsIconic(w) == 0 && GetWindowLongPtrW(w, -20) & 0x0800_0080 == 0 && GetWindowTextLengthW(w) > 0 };
            if plain && !self.ours(w) { return w }
            w = unsafe { GetWindow(w, 2) };
        }
        null_mut()
    }
    fn fold(&mut self) { self.fold_to(self.to < 0.5) }
    fn fold_to(&mut self, open: bool) {
        self.to = open as u8 as f32;
        unsafe { SetTimer(self.h, 2, 15, null()) };
    }
    /// While the tools steer, only the cloud stays, and clicks go through it to the programs below.
    fn steer(&mut self, on: bool) {
        if self.hidden == on { return }
        self.hidden = on;
        self.view.steer = on;
        guard::steer(on);
        unsafe { SetWindowLongPtrW(self.h, -20, GetWindowLongPtrW(self.h, -20) & !0x20 | if on { 0x20 } else { 0 }) };
        if on {
            self.back = self.to > 0.5;
            self.fold_to(false);
            // The program the user had in front before Deepdive gets the keyboard again, as the tools work on the window in front.
            unsafe { if self.ours(GetForegroundWindow()) { let to = if IsWindowVisible(self.front) != 0 && IsIconic(self.front) == 0 { self.front } else { self.below() }; if !to.is_null() { SetForegroundWindow(to); } } }
        }
        // After the work the card comes back, except in talk mode, where the big bubbles are enough.
        else if self.back && self.ears.is_none() { self.fold_to(true); }
        self.dirty = true;
    }
    /// One step of opening or closing. Says if it goes on.
    fn slide(&mut self) -> bool {
        let d = self.to - self.view.open;
        self.view.open = if d.abs() < 0.02 { self.to } else { self.view.open + d * 0.3 };
        self.view.birth = (self.view.birth + 0.05).min(1.0);
        self.dirty = true;
        self.paint();
        self.place();
        if self.view.open == 1.0 && d != 0.0 { unsafe { SetFocus(self.typing()) }; }
        self.view.open != self.to || self.view.birth < 1.0
    }
    fn act(&mut self, a: Act) {
        if TRACE.get().is_some() { eprintln!("act {a:?}"); if matches!(a, Act::Idea(_) | Act::Login) { return } }
        match a {
            Act::Close => unsafe { PostMessageW(self.h, 0x10, 0, 0); },
            Act::Minimize => unsafe { ShowWindow(self.h, 6); },
            Act::Fold => self.fold(),
            Act::Mic => { self.talk(); self.keep(); }
            Act::Send => self.send(),
            Act::Stop => if self.subs.is_some() { subs::end(); self.subs = None; self.view.subs = false; self.note("Untertitel beendet."); } else if watch::orders().is_some() { watch::end(); self.view.watch = false; self.halt(); self.busy(false); self.note("Daueraufträge beendet."); } else if self.view.busy { self.halt() } else if self.ears.is_some() { self.quiet_ears(); self.keep(); } else { self.flash("Gerade läuft nichts") },
            Act::Speed(i) => {
                self.view.speed = i;
                let (m, e) = SPEEDS[i];
                // If the running Claude does not listen any more, the next message starts a new one.
                let gone = if let Some(Brain::Claude(a)) = &mut self.agent { a.switch(m, e).is_err() } else { false };
                if gone { self.agent = None; }
                self.flash(["Ab jetzt Blitz", "Ab jetzt schnell", "Ab jetzt gründlich"][i]);
            }
            Act::Voice => { self.aloud(!self.view.voice); self.mouth.hush(); if let Some(Brain::Gemini(g)) = &self.agent { g.hush(); } }
            Act::Login => if let Err(e) = agent::login() { self.note(&e) },
            Act::Idea(i) => { self.tell(t(look::IDEAS[i])); }
            Act::Brain(g) => self.choose(g),
            Act::Model => self.ask_model(true),
            Act::ModelPage => if let Some(m) = maker(self.view.brain) { net::browse(m.models) },
            Act::ModelEnd => self.ask_model(false),
            Act::Lang => { crate::lang::next(); self.view.model = self.model_name(); self.sizes_again(); unsafe { InvalidateRect(self.input, null(), 1); InvalidateRect(self.secret, null(), 1); } self.flash(t("Sprache: Deutsch")); }
            Act::Access(on) => {
                self.view.full = on;
                guard::full(on);
                let _ = if on { std::fs::write(freed(), "1") } else { std::fs::remove_file(freed()) };
                self.note(if on { "Vollzugriff an. Ich frage nicht mehr pro Programm. Gesperrte Programme bleiben gesperrt, und Maus bewegen, Esc Esc oder der schwarze Knopf stoppen wie immer." } else { "Ich frage wieder vor jedem neuen Programm." });
            }
            Act::Key => self.ask_key(true),
            Act::KeyPage => match maker(self.view.brain) { Some(m) => net::browse(m.page), None => gemini::key_page() },
            Act::KeyDrop => { net::of(key_of(self.view.brain), net::forget_key); self.choose(0); self.flash("Key gelöscht"); }
            Act::KeyEnd => if net::of(key_of(self.view.brain), net::has_key) { self.ask_key(false) } else { self.choose(0) },
            Act::Credit => self.ask_credit(true),
            Act::Bill => net::browse("https://aistudio.google.com/billing"),
            Act::CreditEnd => self.ask_credit(false),
        }
        self.dirty = true;
    }
    fn aloud(&mut self, on: bool) { self.view.voice = on; voice::ALOUD.store(on, SeqCst); }
    /// Switches who answers. Each keeps its own conversation only while it is chosen.
    fn choose(&mut self, brain: usize) {
        let brain = brain.min(4);
        if self.view.keying { self.ask_key(false); }
        if self.view.crediting { self.ask_credit(false); }
        if self.view.modeling { self.ask_model(false); }
        if self.view.brain != brain {
            let talked = self.view.mic != Mic::Off;
            self.quiet_ears();
            if self.view.busy { self.halt(); }
            self.agent = None;
            gemini::forget();
            self.busy(false);
            (self.halt, self.said) = (0, false);
            (self.view.brain, self.view.gemini, self.view.login) = (brain, brain == 2, false);
            self.view.model = self.model_name();
            let _ = std::fs::write(chosen(), brain.to_string());
            if self.view.says.iter().any(|m| m.0 != Who::Note) { self.note(&t("Ab jetzt antwortet {}. Es kennt das bisher Gesagte nicht.").replace("{}", look::BRAINS[brain])); }
            if talked { self.note(t("Der Redemodus ist aus. Klick aufs Mikrofon, um weiterzureden.")); }
        }
        self.view.has_key = net::of(key_of(brain), net::has_key);
        if brain == 2 && !self.view.has_key || maker(brain).is_some_and(|m| m.key && !self.view.has_key) { self.ask_key(true); }
        else if maker(brain).is_some_and(|m| m.model().is_empty()) { self.ask_model(true); }
        self.dirty = true;
    }
    fn model_name(&self) -> String { maker(self.view.brain).map_or(String::new(), |m| m.model()) }
    /// The sizes of the messages depend on the words, so they are measured again.
    fn sizes_again(&mut self) { self.view.sizes.clear(); self.dirty = true; }
    /// Opens or closes the card for the model of OpenAI, OpenRouter or the local server. The name is typed into the usual field.
    fn ask_model(&mut self, on: bool) {
        if self.view.keying { self.ask_key(false); }
        if self.view.crediting { self.ask_credit(false); }
        (self.view.modeling, self.view.model) = (on && maker(self.view.brain).is_some(), self.model_name());
        ASKING.store(if self.view.modeling { 2 } else { 0 }, SeqCst);
        unsafe { SetWindowTextW(self.input, wide("").as_ptr()); InvalidateRect(self.input, null(), 1); }
        self.dirty = true;
        self.place();
        unsafe { SetFocus(self.typing()) };
    }
    fn take_model(&mut self) {
        let typed = self.typed();
        let Some(m) = maker(self.view.brain) else { return };
        if typed.is_empty() { return }
        match m.take(&typed) {
            Ok(said) => { self.agent = None; self.view.model = m.model(); unsafe { SetWindowTextW(self.input, wide("").as_ptr()) }; self.flash(said); if !m.model().is_empty() && typed.starts_with("http") == false { self.ask_model(false); } }
            Err(e) => self.flash(&e),
        }
        self.dirty = true;
    }
    fn typed(&self) -> String {
        unsafe {
            let mut b = vec![0u16; GetWindowTextLengthW(self.input) as usize + 1];
            let n = GetWindowTextW(self.input, b.as_mut_ptr(), b.len() as i32);
            String::from_utf16_lossy(&b[..n.max(0) as usize]).trim().to_string()
        }
    }
    /// Opens or closes the card for the key.
    fn ask_key(&mut self, on: bool) {
        (self.view.crediting, self.view.modeling) = (false, false);
        ASKING.store(0, SeqCst);
        (self.view.keying, self.view.has_key) = (on, net::of(key_of(self.view.brain), net::has_key));
        unsafe { SetWindowTextW(self.secret, wide("").as_ptr()) };
        self.dirty = true;
        self.place();
        unsafe { SetFocus(self.typing()) };
    }
    /// Opens or closes the card for the credit at Google. The amount is typed into the usual field.
    fn ask_credit(&mut self, on: bool) {
        if self.view.keying { self.ask_key(false); }
        if self.view.modeling { self.ask_model(false); }
        (self.view.crediting, self.view.credit) = (on, crate::credit::left());
        ASKING.store(on as u8, SeqCst);
        unsafe { SetWindowTextW(self.input, wide("").as_ptr()); InvalidateRect(self.input, null(), 1); }
        self.dirty = true;
        self.place();
        unsafe { SetFocus(self.typing()) };
    }
    fn take_credit(&mut self) {
        let t = unsafe {
            let mut b = vec![0u16; GetWindowTextLengthW(self.input) as usize + 1];
            let n = GetWindowTextW(self.input, b.as_mut_ptr(), b.len() as i32);
            String::from_utf16_lossy(&b[..n.max(0) as usize]).trim().to_string()
        };
        if t.is_empty() { return }
        match crate::credit::load(&t) {
            Ok(_) => { self.view.credit = crate::credit::left(); unsafe { SetWindowTextW(self.input, wide("").as_ptr()) }; self.flash("Guthaben eingetragen"); }
            Err(e) if e.contains("speichern") => self.flash("Speichern ging nicht"),
            Err(_) => self.flash("Nur der Betrag, z. B. 16.74"),
        }
        self.dirty = true;
    }
    fn take_key(&mut self) {
        let mut b = unsafe { let mut b = vec![0u16; GetWindowTextLengthW(self.secret) as usize + 1]; GetWindowTextW(self.secret, b.as_mut_ptr(), b.len() as i32); b };
        let k = String::from_utf16_lossy(&b[..b.len() - 1]);
        b.fill(0);
        if k.trim().is_empty() { return }
        let brain = self.view.brain;
        if let Err(e) = net::of(key_of(brain), || net::save_key(&k)) { self.flash("Das sieht nicht wie ein API-Key aus"); if e.contains("speichern") || e.contains("schützen") { self.ask_key(false); self.note(&e); } return }
        self.ask_key(false);
        self.agent = None;
        gemini::forget();
        if brain == 2 { self.note("Key gespeichert. Ich verbinde mich mit Gemini."); self.wake(); } else { self.note("Key gespeichert."); }
    }
    fn quiet_ears(&mut self) {
        if self.ears.take().is_some() { self.mouth.hush(); self.live(""); self.view.mic = Mic::Off; if !self.view.gemini { self.aloud(self.aloud); } }
    }
    /// Remembers whether the user wants talk mode, so the next start listens again. With talk mode on, only cloud and pill stay.
    fn keep(&mut self) {
        let on = self.ears.is_some();
        let _ = if on { std::fs::write(kept(), "1") } else { std::fs::remove_file(kept()) };
        if on { self.fold_to(false); }
    }
    /// At the start: listen again if the user left talk mode on. Not with Gemini, where listening sends sound to Google and can cost money.
    fn resume(&mut self) {
        if kept().exists() && !self.view.gemini && self.ears.is_none() && voice::installed() { self.talk(); if self.ears.is_some() { self.fold_to(false); } }
    }
    /// Switches the talk mode on or off.
    fn talk(&mut self) {
        if self.view.keying || self.view.crediting || self.view.modeling { return }
        if self.ears.is_some() { return self.quiet_ears() }
        if !self.view.gemini && !voice::installed() { return self.note("Für den Redemodus fehlt der Ordner „deepdive_speech“ neben dem Programm.") }
        if self.view.gemini && !self.wake() { return }
        self.listen();
        self.aloud = self.view.voice;
        self.view.mic = Mic::On;
        self.note(if self.view.gemini { "Redemodus an. Alles, was das Mikrofon hört, geht jetzt an Google. „Stopp“ stoppt alles." } else { "Redemodus an. Rede einfach los. „Stopp“ stoppt alles." });
        self.wake();
    }
    fn listen(&mut self) {
        let h = self.h as usize;
        let tap: Option<voice::Tap> = if let Some(Brain::Gemini(g)) = &self.agent { Some(Box::new(g.ear())) } else { None };
        self.ears = Some(Listener::start(move |e| { EVENTS.lock().unwrap().push(Note::Voice(e)); unsafe { PostMessageW(h as H, 0x8010, 0, 0) }; }, tap));
    }
    /// After a stop the tools stay locked until the user says something new.
    fn again(&mut self) { if self.halt != 0 || guard::stopped() { guard::go(); self.halt = 0; if let Some(Brain::Gemini(g)) = &self.agent { g.resume(); } } }
    fn mute(&mut self) {
        if let Some(e) = &self.ears {
            let m = !e.mute.load(SeqCst);
            e.mute.store(m, SeqCst);
            self.view.mic = if m { Mic::Muted } else { Mic::On };
            self.dirty = true;
        }
    }
    /// Shows what is being said: in the window, or at the bottom of the screen while the window is away.
    fn live(&mut self, t: &str) {
        self.view.live = t.into();
        self.dirty = true;
    }
    fn heard(&mut self, e: Heard) {
        if self.ears.is_none() { return }
        match e {
            // Gemini hears by itself. This PC only listens for "Stopp", and for new words after it.
            Heard::Partial(_) if self.view.gemini => {}
            Heard::Final(_) if self.view.gemini => self.again(),
            Heard::Stop if self.view.gemini => {
                self.live("");
                self.flash("Gestoppt");
                // Stop even if Gemini has not begun to act yet.
                self.busy(true);
                self.halt();
                self.alive = guard::now();
            }
            Heard::Partial(t) => { self.cut = guard::now() + 2500; self.mouth.hush(); self.live(&t); }
            Heard::Final(t) => { self.mouth.hush(); self.live(""); self.tell(&t); }
            Heard::Stop => { self.mouth.hush(); self.live(""); self.flash("Gestoppt"); self.halt(); }
            Heard::Broken(e) => { self.ears = None; self.view.mic = Mic::Off; self.aloud(self.aloud); self.note(&e); }
        }
    }
    /// Connects to Google if there is no connection.
    fn dial(&mut self) -> bool {
        let Some(key) = net::load_key() else { self.ask_key(true); return false };
        let h = self.h as usize;
        self.run += 1;
        let run = self.run;
        self.agent = Some(Brain::Gemini(Gemini::start(key, move |e| { EVENTS.lock().unwrap().push(Note::Agent(run, e)); unsafe { PostMessageW(h as H, 0x8010, 0, 0) }; })));
        self.since = guard::now();
        (self.view.linking, self.dirty) = (true, true);
        true
    }
    /// Starts Claude Code if it is not running. It needs a moment, so this happens early.
    fn wake(&mut self) -> bool {
        let (m, e) = SPEEDS[self.view.speed];
        if self.agent.is_some() { return true }
        if self.view.gemini { return self.dial() }
        let h = self.h as usize;
        self.run += 1;
        let run = self.run;
        if let Some(mk) = maker(self.view.brain) {
            if mk.key && !net::of(mk.id, net::has_key) { self.ask_key(true); return false }
            if mk.model().is_empty() { self.ask_model(true); return false }
            self.agent = Some(Brain::Chat(Chat::start(mk, move |e| { EVENTS.lock().unwrap().push(Note::Agent(run, e)); unsafe { PostMessageW(h as H, 0x8010, 0, 0) }; })));
            return true
        }
        match Agent::start(m, e, move |e| { EVENTS.lock().unwrap().push(Note::Agent(run, e)); unsafe { PostMessageW(h as H, 0x8010, 0, 0) }; }) {
            Ok(a) => { self.agent = Some(Brain::Claude(a)); true }
            Err(e) => { self.note(&e); false }
        }
    }
    fn send(&mut self) {
        if self.view.keying { return self.take_key() }
        if self.view.crediting { return self.take_credit() }
        if self.view.modeling { return self.take_model() }
        let t = unsafe {
            let mut b = vec![0u16; GetWindowTextLengthW(self.input) as usize + 1];
            let n = GetWindowTextW(self.input, b.as_mut_ptr(), b.len() as i32);
            String::from_utf16_lossy(&b[..n.max(0) as usize]).trim().to_string()
        };
        if t.is_empty() { return }
        self.mouth.hush();
        if self.tell(&t) { unsafe { SetWindowTextW(self.input, wide("").as_ptr()) }; self.place(); }
    }
    /// Gives Claude a message, typed or spoken, also in the middle of a task.
    fn tell(&mut self, t: &str) -> bool {
        guard::go();
        (self.halt, self.cut, self.woke) = (0, 0, 0);
        if !self.wake() { watch::log("no wake"); return false }
        if let Some(a) = &mut self.agent {
            if let Err(e) = a.say(t) { watch::log(&format!("say failed {e}")); self.agent = None; self.note(&e); return false }
        }
        self.said = false;
        self.unsaid.clear();
        self.alive = guard::now();
        self.flush();
        if watch::standing(t) { watch::add(t); }
        self.view.say(Who::User, t, false);
        self.view.login = false;
        self.busy(true);
        self.dirty = true;
        true
    }
    /// What Gemini heard becomes a message as soon as it answers.
    fn flush(&mut self) {
        if !self.view.gemini || self.view.live.trim().is_empty() { return }
        let t = std::mem::take(&mut self.view.live);
        if watch::standing(&t) { watch::add(&t); }
        self.view.say(Who::User, t.trim(), false);
        (self.said, self.dirty) = (false, true);
    }
    fn halt(&mut self) {
        self.mouth.hush();
        self.unsaid.clear();
        if !self.view.busy { return }
        guard::stop();
        if self.halt == 0 { self.halt = guard::now(); self.note("Gestoppt."); if let Some(a) = &mut self.agent { a.interrupt(); } }
        self.show();
    }
    fn show(&mut self) { self.steer(false); self.cap = guard::now() + 9000; }
    /// Standing orders: while there are some, the brain is woken whenever the screen has changed, and checks them.
    fn watch(&mut self) {
        let now = guard::now();
        if now < self.watch.0 { return }
        if self.watch.0 == 0 { watch::log("panel up"); }
        self.watch.0 = now + 700;
        // The credit goes down while Gemini works, so the number in the window follows.
        let left = crate::credit::left();
        if left.map(|v| (v * 100.0).round()) != self.view.credit.map(|v| (v * 100.0).round()) { self.view.credit = left; self.dirty = true; }
        // For measuring without mouse and keyboard: DEEPDIVE_TASK names a file whose text is taken as a typed message.
        if let Some(f) = std::env::var_os("DEEPDIVE_TASK") {
            if let Ok(t) = std::fs::read_to_string(&f) { if !t.trim().is_empty() {
                let _ = std::fs::write(&f, "");
                watch::log(&format!("task {}", t.chars().take(12).collect::<String>()));
                match t.trim() { "!gemini" => self.choose(2), "!claude" => self.choose(0), "!openai" => self.choose(1), "!openrouter" => self.choose(3), "!local" => self.choose(4), "!modell" => self.ask_model(true), "!modell-zu" => self.ask_model(false), "!stop" => self.halt(), "!guthaben" => self.ask_credit(true), "!guthaben-zu" => self.ask_credit(false), "!blitz" => self.act(Act::Speed(0)), "!schnell" => self.act(Act::Speed(1)), t if self.view.crediting => { unsafe { SetWindowTextW(self.input, wide(t).as_ptr()) }; self.send(); watch::log(&format!("credit {:?} {}", self.view.credit, self.view.flash)); } t => { self.tell(t); } }
                return
            } }
        }
        // Subtitles are switched by the tools, through a small file.
        let want = subs::wanted();
        if want.as_deref() != self.subs.as_ref().map(|s| s.lang.as_str()) {
            self.subs = None;
            if let Some(l) = want { match net::load_key() { Some(k) => self.subs = Some(Subs::start(k, &l)), None => { subs::end(); self.note("Für die Untertitel fehlt der API-Key von Gemini."); } } }
        }
        let broken = self.subs.as_ref().and_then(|s| s.said.lock().unwrap().error.take());
        if let Some(e) = broken { subs::end(); self.subs = None; self.note(&e); }
        if self.view.subs != self.subs.is_some() { self.view.subs = self.subs.is_some(); self.dirty = true; }
        let orders = watch::orders();
        if self.view.watch != orders.is_some() { self.view.watch = orders.is_some(); self.dirty = true; }
        let Some(orders) = orders else { return };
        // Esc Esc or "Stopp" also ends the orders.
        if guard::stopped() { watch::end(); self.note("Daueraufträge beendet."); return }
        // Gemini may stay silent after a wake-up, and then the next look must not wait for long.
        if self.view.busy && self.woke != 0 && self.view.gemini && self.alive <= self.woke && now > self.woke + 6000 { self.woke = 0; self.busy(false); watch::log("silent"); }
        if self.view.busy || self.halt != 0 || voice::TALKING.load(SeqCst) { self.watch.1 = now; return }
        if now < self.watch.1 + if self.view.gemini { 2500 } else { 9000 } { return }
        let Some(sig) = watch::sight() else { return };
        // Without a change it still looks now and then, for small things the coarse look misses.
        let due = now > self.watch.1 + if self.view.gemini { 30_000 } else { 90_000 };
        if !due && !watch::changed(&sig, &self.sight) { return }
        self.sight = sig;
        if !self.wake() { return }
        let msg = format!("⟳ Time to check. Standing orders: {orders}\nLook at the screen now and check carefully. Only if you clearly see that the condition of an order holds right now and you have not already done it for this very situation, do what it says without asking. Otherwise do nothing and {}. Do not explain, do not ask, do not say that you are watching.", if self.view.gemini { "stay silent and say nothing at all" } else { "answer with only a dot" });
        if let Some(a) = &mut self.agent { if a.say(&msg).is_err() { self.agent = None; return } }
        (self.said, self.alive, self.watch.1, self.woke) = (false, now, now, now);
        watch::log("wake");
        self.unsaid.clear();
        self.busy(true);
    }
    fn on(&mut self, e: Event) {
        self.alive = guard::now();
        match e {
            Event::Ready if maker(self.view.brain).is_some() => {}
            Event::Ready => { self.view.linking = false; self.flash("Verbunden"); }
            Event::Broken(e) => { self.view.linking = false; self.quiet_ears(); self.note(&e); self.since = 0; }
            Event::Heard(t) => {
                self.view.live += &t;
                self.dirty = true;
                // Without the speech model on this PC, new words end a stop only here.
                if !voice::installed() && self.halt != 0 && guard::now() > self.halt + 1500 && !voice::wants_stop(&self.view.live) { self.again(); }
                if self.halt == 0 && !self.view.busy { guard::go(); }
            }
            Event::Busy => { self.flush(); if self.halt == 0 { self.busy(true); } }
            Event::Text(_) if self.halt != 0 => {}
            // The answer to a wake-up with nothing to do.
            Event::Text(t) if self.woke != 0 && !self.said && t.trim().trim_matches('.').is_empty() => {}
            Event::Text(t) => {
                self.flush();
                self.busy(true);
                self.view.say(Who::Claude, if self.said { &t } else { t.trim_start() }, self.said);
                self.said = true;
                self.dirty = true;
                if self.view.gemini { return }
                self.unsaid += &t;
                self.speak(false);
            }
            Event::Tool(t) => {
                self.flush();
                self.busy(true);
                self.speak(true);
                self.said = false;
                // Make room before Claude clicks. The status pill stays visible.
                if ["act", "reflex", "focus", "live", "open"].contains(&t.as_str()) { self.steer(true); }
            }
            Event::Done { error, login } => {
                watch::log(&format!("done {}", error.as_deref().unwrap_or("")));
                self.woke = 0;
                self.flush();
                self.busy(false);
                self.show();
                if login { self.view.login = true; self.agent = None; self.note("Claude Code ist nicht angemeldet. Melde dich an und schick die Aufgabe danach noch einmal."); }
                else if let (Some(e), 0) = (error, self.halt) { self.note(&e) }
                self.speak(true);
                self.said = false;
            }
            Event::Gone if self.view.gemini => {
                self.agent = None;
                self.view.linking = false;
                ui::own_pointers();
                self.flush();
                if self.view.busy && self.since != 0 && self.halt == 0 { self.note("Die Verbindung zu Gemini ging zu. Schick es bitte noch einmal."); }
                self.busy(false);
                self.show();
                // While the user talks, a long connection that ends is replaced at once. One that breaks early is not.
                if self.ears.is_some() {
                    let muted = self.view.mic == Mic::Muted;
                    if self.since != 0 && guard::now() > self.since + 20_000 && !muted && self.dial() { self.ears = None; self.listen(); }
                    else { self.quiet_ears(); self.note("Der Redemodus ist aus."); }
                }
            }
            Event::Gone => {
                ui::own_pointers();
                let claude = matches!(self.agent.take(), Some(Brain::Claude(_)));
                if claude && self.view.busy { self.note("Claude Code wurde beendet. Schick die Aufgabe noch einmal."); }
                self.busy(false);
                self.show();
            }
        }
    }
    /// Reads finished sentences aloud while Claude is still writing.
    fn speak(&mut self, all: bool) {
        let s = voice::sentences(&mut self.unsaid, all);
        // Whoever is interrupted stops talking.
        if !self.view.voice || self.halt != 0 || guard::now() < self.cut { return }
        for t in &s { self.mouth.say(t); }
    }
    fn tick(&mut self) {
        self.tick += 1;
        let tr = self.tick % 20 == 0 && std::env::var_os("DEEPDIVE_TICKS").is_some();
        if tr { watch::log(&format!("tick {} iconic {} busy {}", self.tick, unsafe { IsIconic(self.h) }, self.view.busy)); }
        // Windows shows the resized text field a moment later, so it is drawn again then.
        if self.redo.get() > 0 { self.redo.set(self.redo.get() - 1); unsafe { RedrawWindow(self.typing(), null(), null_mut(), 0x105) }; }
        if self.view.busy {
            if self.halt == 0 && guard::stopped() { self.halt(); }
            // Claude normally ends by itself after a stop. If not, end it.
            if self.halt != 0 && guard::now() > self.halt + 8000 { if !self.view.gemini { self.agent = None; } self.busy(false); self.said = false; }
            // Gemini may decide not to answer at all.
            else if self.view.gemini && self.halt == 0 && !self.hidden && !voice::TALKING.load(SeqCst) && guard::now() > self.alive + 45_000 { self.busy(false); }
        }
        if self.flash != 0 && guard::now() > self.flash { self.flash = 0; self.view.flash.clear(); self.dirty = true; }
        let f = unsafe { GetForegroundWindow() };
        if !f.is_null() && !self.ours(f) { self.front = f; }
        if guard::dart_left() { guard::dart(false); ui::own_pointers(); }
        if unsafe { IsIconic(self.h) } != 0 { return }
        let mut p = Point::default();
        unsafe { GetCursorPos(&mut p) };
        let hot = if !self.hidden && unsafe { WindowFromPoint(p) } == self.h { let (x, y) = self.local(p); self.view.at(x, y) } else { None };
        let talking = voice::TALKING.load(SeqCst);
        // What the tools report counts only while they are in use.
        let told = if self.view.busy && guard::now() < guard::used_at() + 10_000 { guard::told() } else { 0 };
        let cap = self.view.busy || talking || self.view.watch || self.view.subs || guard::now() < self.cap;
        if (hot, talking, told, cap) != (self.view.hot, self.view.talking, self.view.told, self.view.cap) { (self.view.hot, self.view.talking, self.view.told, self.view.cap) = (hot, talking, told, cap); self.dirty = true; }
        let level = if self.view.mic == Mic::On { voice::LEVEL.load(SeqCst) as f32 / 100.0 } else { 0.0 };
        let want = self.view.wanted(level);
        let fading = (want - self.view.lively).abs() > 0.01;
        self.view.lively += (want - self.view.lively) * 0.25;
        // Print, or Windows and Shift: the user wants a picture of the screen, so the window shows itself for a while.
        let held = |k: i32| unsafe { GetAsyncKeyState(k) } as u16 & 0x8000 != 0;
        if self.glass.is_some() && (held(0x2C) || held(0x10) && (held(0x5B) || held(0x5C))) { self.shown = guard::now() + 12_000; self.veil(); }
        if self.shown != 0 && guard::now() > self.shown { self.shown = 0; self.veil(); self.next = guard::now() + 120; }
        if let Some(s) = &mut self.subs { s.show(); }
        if tr { watch::log("t-watch"); }
        self.watch();
        if tr { watch::log("t-behind"); }
        self.look_behind();
        if tr { watch::log("t-paint"); }
        let moving = self.view.busy || talking || self.view.mic == Mic::On || fading;
        if self.dirty || self.dirty_glass || moving { self.paint(); }
    }
    /// From the screen to the sizes used for drawing.
    fn local(&self, p: Point) -> (f32, f32) {
        let mut r = Rect::default();
        unsafe { GetWindowRect(self.h, &mut r) };
        ((p.x - r.l) as f32 / self.k, (p.y - r.t) as f32 / self.k)
    }
    fn copy(&mut self, x: f32, y: f32) {
        let Some(t) = self.view.message(x, y).map(|t| wide(&t.replace('\n', "\r\n"))) else { return };
        unsafe {
            if OpenClipboard(self.h) == 0 { return }
            EmptyClipboard();
            let g = GlobalAlloc(2, t.len() * 2);
            let p = GlobalLock(g);
            if !p.is_null() { std::ptr::copy_nonoverlapping(t.as_ptr() as *const u8, p, t.len() * 2); GlobalUnlock(g); SetClipboardData(13, g); }
            CloseClipboard();
        }
        self.flash("Nachricht kopiert");
    }
}

fn with<T>(f: impl FnOnce(&mut Panel) -> T) -> Option<T> { P.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f))) }

fn point(l: isize) -> Point { Point { x: (l & 0xFFFF) as i16 as i32, y: (l >> 16 & 0xFFFF) as i16 as i32 } }

/// With DEEPDIVE_TRACE the window reports clicks and buttons, for tests with a real mouse. Ideas and the sign-in are then only reported.
static TRACE: std::sync::OnceLock<()> = std::sync::OnceLock::new();

fn freed() -> std::path::PathBuf { kept().with_file_name("deepdive_full_access.txt") }
fn kept() -> std::path::PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("deepdive_listen.txt"))).unwrap_or("deepdive_listen.txt".into()) }

extern "system" fn proc_(h: H, m: u32, w: usize, l: isize) -> isize {
    if TRACE.get().is_some() && matches!(m, 0x06 | 0x07 | 0x08 | 0x21 | 0xA1 | 0x201 | 0x202 | 0x203) { eprintln!("msg {m:x} {w:x} {} {}", point(l).x, point(l).y); }
    match m {
        0x8012 => { net::carry(); watch::end(); subs::end(); with(|p| { p.view.full = freed().exists(); guard::full(p.view.full); p.dirty = true; p.resume(); }); }
        0x8010 => {
            let all: Vec<Note> = std::mem::take(&mut *EVENTS.lock().unwrap());
            for e in all { with(|p| match e { Note::Agent(run, e) => if run == p.run { p.on(e) }, Note::Voice(e) => p.heard(e) }); }
        }
        0x8011 => { with(|p| p.place()); }
        0x113 if w == 2 => if with(Panel::slide) == Some(false) { unsafe { KillTimer(h, 2) }; },
        0x113 => { with(Panel::tick); }
        0x312 if w == 2 => { with(Panel::mute); }
        0x312 => unsafe {
            with(|p| { p.steer(false); p.fold_to(true); });
            ShowWindow(h, 9);
            SetForegroundWindow(h);
            PostMessageW(h, 0x8011, 0, 0);
        },
        // The text field sits in a window of its own. If a click first activated this window, the focus would jump to and fro
        // in the middle of the click. So the click only presses the button, and the text field gets the focus afterwards.
        0x21 => return 3,
        0x202 => { if let Some(i) = with(|p| if p.view.open >= 1.0 && !p.hidden { p.typing() } else { null_mut() }) { if !i.is_null() && unsafe { IsIconic(h) } == 0 { unsafe { SetForegroundWindow(h); SetFocus(i) }; } } }
        // The header moves the window, except for its buttons.
        0x84 => return with(|p| { let (x, y) = p.local(point(l)); if p.view.grip(x, y) { 2 } else { 1 } }).unwrap_or(1),
        0xA3 => { with(Panel::fold); }
        0x201 | 0x203 => { with(|p| { let q = point(l); if let Some(a) = p.view.at(q.x as f32 / p.k, q.y as f32 / p.k) { p.act(a) } p.paint(); }); }
        0x205 => { with(|p| { let q = point(l); p.copy(q.x as f32 / p.k, q.y as f32 / p.k) }); }
        0x20A => { with(|p| { p.view.scroll_by((w >> 16) as i16 as f32 * 0.5); p.dirty = true; }); }
        0x03 | 0x05 => unsafe { PostMessageW(h, 0x8011, 0, 0); },
        0x07 => { if let Some(i) = with(|p| p.typing()) { unsafe { SetFocus(i) }; } }
        0x1A => { with(Panel::theme); }
        0x02 => { drop(P.with(|p| p.take())); ui::own_pointers(); unsafe { PostQuitMessage(0) } }
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    if m == 0x03 { with(|p| p.place()); }
    0
}

/// The window around the text field.
extern "system" fn host_proc(h: H, m: u32, w: usize, l: isize) -> isize {
    match m {
        0x133 => unsafe { SetTextColor(w as H, COLORS[1].load(SeqCst)); SetBkColor(w as H, COLORS[0].load(SeqCst)); BRUSH.load(SeqCst) as isize },
        0x111 if w >> 16 == 0x300 => { with(|p| unsafe { PostMessageW(p.h, 0x8011, 0, 0) }); 0 }
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}
/// The text field, plus a gray hint while it is empty.
extern "system" fn edit_proc(h: H, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        if m == 0x20A { return with(|p| SendMessageW(p.h, m, w, l)).unwrap_or(0) }
        let r = CallWindowProcW(EDIT.load(SeqCst), h, m, w, l);
        if m == 0x0F && GetWindowTextLengthW(h) == 0 {
            let dc = GetDC(h);
            let old = SelectObject(dc, SendMessageW(h, 0x31, 0, 0) as H);
            SetBkMode(dc, 1);
            SetTextColor(dc, COLORS[2].load(SeqCst));
            let t: Vec<u16> = if GetWindowLongPtrW(h, -16) & 0x20 != 0 { t("API-Key hier einfügen") } else { match ASKING.load(SeqCst) { 1 => t("Guthaben in US-Dollar"), 2 => t("Name des Modells"), _ => t("Schreib eine Aufgabe") } }.encode_utf16().collect();
            TextOutW(dc, 3, 0, t.as_ptr(), t.len() as i32);
            SelectObject(dc, old);
            ReleaseDC(h, dc);
        }
        r
    }
}

fn icon(n: i32) -> H {
    let Ok(mut d) = Dib::new(n, n) else { return null_mut() };
    let c = d.canvas();
    c.clear(0);
    c.cloud(n as f32 / 2.0, n as f32 * 0.47, n as f32 * 0.46, look::TINTS[0], 1.0, 0.0);
    drop(c);
    unsafe {
        let (color, mask) = (CreateBitmap(n, n, 1, 32, d.bytes().as_ptr() as *const _), CreateBitmap(n, n, 1, 1, null()));
        let i = CreateIconIndirect(&IconInfo { icon: 1, x: 0, y: 0, mask, color });
        DeleteObject(color);
        DeleteObject(mask);
        i
    }
}

pub fn open() -> R<()> {
    guard::share(&std::process::id().to_string());
    if std::env::var_os("DEEPDIVE_TRACE").is_some() { let _ = TRACE.set(()); }
    unsafe {
        let (inst, name) = (GetModuleHandleW(null()), wide("DeepdivePanel"));
        let mut area = Rect::default();
        SystemParametersInfoW(0x30, 0, &mut area, 0);
        // On a small screen everything gets a bit smaller, so that the window fits.
        let k = (GetDpiForSystem() as f32 / 96.0).min((area.b - area.t) as f32 / (look::FULL + 24.0));
        let class = |name: &[u16], proc_: Proc| RegisterClassW(&WndClass { style: 8, proc_, cls_extra: 0, wnd_extra: 0, inst, icon: icon(32), cursor: LoadCursorW(null_mut(), 32512), brush: null_mut(), menu: null(), name: name.as_ptr() });
        let host_name = wide("DeepdiveInput");
        class(&name, proc_);
        class(&host_name, host_proc);
        let (w, h) = (((look::W + 2.0 * PAD) * k) as i32, ((look::FULL + 2.0 * PAD) * k) as i32);
        // Floats over the other windows, at the top in the middle, with a button in the taskbar.
        // For tests the window can stay beside the screen, without taking the focus.
        let mode = std::env::var("DEEPDIVE_AWAY").unwrap_or_default();
        let (away, quiet) = (mode == "1", !mode.is_empty());
        let x = if away { -9000 } else { (area.l + area.r - w) / 2 };
        let win = CreateWindowExW(if quiet { 0x08080088 } else { 0x000C0008 }, name.as_ptr(), wide(crate::NAME).as_ptr(), 0x800A0000, x, area.t - ((PAD - 10.0) * k) as i32, w, h, null_mut(), null_mut(), inst, null());
        if win.is_null() { return Err("Windows opens no window".into()) }
        SendMessageW(win, 0x80, 1, icon(64) as isize);
        let host = CreateWindowExW(0x88, host_name.as_ptr(), wide(crate::NAME).as_ptr(), 0x80000000, 0, 0, 10, 10, win, null_mut(), inst, null());
        let input = CreateWindowExW(0, wide("EDIT").as_ptr(), wide("").as_ptr(), 0x50001044, 0, 0, 10, 10, host, 20 as H, inst, null());
        SendMessageW(input, 0x30, CreateFontW(-(14.0 * k) as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()) as usize, 1);
        SendMessageW(input, 0xD3, 3, (3 | 3 << 16) as isize);
        EDIT.store(SetWindowLongPtrW(input, -4, edit_proc as *const () as isize), SeqCst);
        let secret = CreateWindowExW(0, wide("EDIT").as_ptr(), wide("").as_ptr(), 0x400000A0, 0, 0, 10, 10, host, 21 as H, inst, null());
        SendMessageW(secret, 0x30, SendMessageW(input, 0x31, 0, 0) as usize, 1);
        SendMessageW(secret, 0xD3, 3, (3 | 3 << 16) as isize);
        SetWindowLongPtrW(secret, -4, edit_proc as *const () as isize);
        let mut p = Panel {
            h: win, k, view: { let b = std::fs::read_to_string(chosen()).ok().and_then(|t| t.trim().parse::<usize>().ok()).filter(|b| *b <= 4).unwrap_or(0); View { open: 1.0, speed: 1, v2: look::v2(), lively: 0.12, brain: b, gemini: b == 2, has_key: net::of(key_of(b), net::has_key), model: maker(b).map_or(String::new(), |m| m.model()), ..View::default() } }, still: Dib::new(w, h)?, frame: Dib::new(w, h)?, dirty: true, dirty_glass: false, redo: Cell::new(0), to: 1.0, flash: 0, tick: 0,
            glass: None, next: 0, away, shown: 0, cost: [0; 3],
            host, input, mouth: Mouth::new(), ears: None, unsaid: String::new(), aloud: false, watch: (0, 0), woke: 0, sight: vec![], subs: None, cut: 0, agent: None, run: 0, hidden: false, said: false, halt: 0, secret, since: 0, alive: 0, back: false, cap: 0, front: null_mut(),
        };
        p.theme();
        p.look_behind();
        p.paint();
        P.with(|x| *x.borrow_mut() = Some(p));
        RegisterHotKey(win, 1, 0x4003, 0x47);
        RegisterHotKey(win, 2, 0x4003, 0x4D);
        SetTimer(win, 1, 50, null());
        PostMessageW(win, 0x8012, 0, 0);
        // The cloud grows into place.
        SetTimer(win, 2, 15, null());
        // If an earlier Deepdive ended badly, the user gets the usual mouse pointers back.
        ui::own_pointers();
        ShowWindow(win, if quiet { 4 } else { 5 });
        with(|p| p.place());
        if !quiet { SetForegroundWindow(win); SetFocus(input); }
        let mut m: Msg = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            // Enter sends, Shift+Enter makes a new line.
            if m.msg == 0x100 && m.w == 0x0D && (m.h == input || m.h == secret) && GetKeyState(0x10) >= 0 { with(Panel::send); continue }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}
