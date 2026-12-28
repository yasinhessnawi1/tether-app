//! Hold Control and Option, say it, let go. Apple's own speech recognition turns it into words
//! on this Mac: nothing that is said leaves it, and no sound is kept.
//!
//! The words go to the mark at the top of the screen. Nothing is sent from here.

use std::time::{Duration, Instant};

/// Shorter than this it was a key combination of another program.
const HELD: Duration = Duration::from_millis(350);

const EVERY: Duration = Duration::from_millis(100);
const SELDOM: Duration = Duration::from_millis(500);

const SHIFT: u64 = 0x2_0000;
const CONTROL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const COMMAND: u64 = 0x10_0000;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Act {
    Start,
    Stop,
    /// Another key came: it was a key combination after all.
    Cancel,
}

/// Knows from the modifier keys, looked at again and again, when somebody wants to talk.
#[derive(Default)]
pub struct Hold {
    /// Since when both are held, and how many keys had been pressed by then.
    since: Option<(Instant, u32)>,
    talking: bool,
    /// Not again before both are let go.
    spoilt: bool,
}

impl Hold {
    /// How long until the next look. Seldom while nobody has touched the computer for a while, and
    /// never slow while the keys are held: then nothing else is touched either.
    pub fn pause(&self, idle: f64) -> Duration {
        if self.since.is_none() && idle > 60.0 { SELDOM } else { EVERY }
    }

    pub fn step(&mut self, flags: u64, keys: u32, now: Instant) -> Option<Act> {
        let held = flags & (SHIFT | CONTROL | OPTION | COMMAND);
        if held & (CONTROL | OPTION) != CONTROL | OPTION {
            let was = std::mem::take(self);
            return was.talking.then_some(Act::Stop);
        }
        if self.spoilt {
            return None;
        }
        let (since, before) = *self.since.get_or_insert((now, keys));
        if keys != before || held != CONTROL | OPTION {
            self.spoilt = true;
            return std::mem::take(&mut self.talking).then_some(Act::Cancel);
        }
        if !self.talking && now.duration_since(since) >= HELD {
            self.talking = true;
            return Some(Act::Start);
        }
        None
    }
}

/// All that was said. After a pause the recogniser may begin its text again from nothing.
#[derive(Default)]
pub struct Script {
    kept: String,
    /// The last text was the end of a part.
    ended: bool,
    now: String,
}

impl Script {
    pub fn heard(&mut self, text: &str, ended: bool) -> String {
        if std::mem::take(&mut self.ended) && !text.starts_with(self.now.as_str()) {
            let part = std::mem::take(&mut self.now);
            self.kept = [self.kept.as_str(), part.as_str()].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" ");
        }
        // An empty last word takes nothing back.
        if !text.trim().is_empty() {
            self.now = text.trim().to_string();
        }
        self.ended = ended;
        [self.kept.as_str(), self.now.as_str()].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }
}

/// What the microphone and the recogniser have to say.
#[derive(Debug)]
pub enum Heard {
    /// macOS asks for permission now; the person holds the keys again after it.
    Permission,
    Words { text: String, done: bool },
    Failed(String),
}

#[cfg(target_os = "macos")]
pub use mac::{busy, cancel, start, stop, turn, watch};

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::panic::AssertUnwindSafe;
    use std::rc::Rc;
    use std::time::Instant;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};

    use super::{Act, Heard, Hold, Script};

    const KEY_DOWN: u32 = 10;
    const ALLOWED: isize = 3;
    const NOT_ASKED: isize = 0;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceFlagsState(state: i32) -> u64;
        fn CGEventSourceCounterForEventType(state: i32, kind: u32) -> u32;
    }
    #[link(name = "Speech", kind = "framework")]
    extern "C" {}
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {}
    #[link(name = "AVFAudio", kind = "framework")]
    extern "C" {}

    type Tell = Rc<dyn Fn(Heard)>;

    struct Talk {
        /// Apple's examples keep it as long as its task.
        _recogniser: Retained<AnyObject>,
        script: Script,
        engine: Retained<AnyObject>,
        request: Retained<AnyObject>,
        task: Retained<AnyObject>,
        listening: bool,
    }

    thread_local! {
        /// On the main thread. The number tells old news from new.
        static TALK: RefCell<(u64, Option<Talk>)> = const { RefCell::new((0, None)) };
    }

    /// Looks at the modifier keys. That needs no permission and does not see what is typed.
    pub fn watch(act: impl Fn(Act) + Send + 'static) {
        std::thread::spawn(move || {
            let mut hold = Hold::default();
            loop {
                std::thread::sleep(hold.pause(crate::app::idle_seconds()));
                // SAFETY: plain getters; 0 is the session of the person who is signed in.
                let (flags, keys) = unsafe { (CGEventSourceFlagsState(0), CGEventSourceCounterForEventType(0, KEY_DOWN)) };
                if let Some(a) = hold.step(flags, keys, Instant::now()) {
                    // These two keys are VoiceOver's own.
                    if a != Act::Start || !voice_over() {
                        act(a);
                    }
                }
            }
        });
    }

    fn voice_over() -> bool {
        // SAFETY: documented getters.
        unsafe {
            let w: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            !w.is_null() && msg_send![w, isVoiceOverEnabled]
        }
    }

    fn string(s: &str) -> Retained<AnyObject> {
        let c = std::ffi::CString::new(s).unwrap_or_default();
        // SAFETY: a C string that ends, copied by the call.
        unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
    }

    fn text(s: *mut AnyObject) -> String {
        if s.is_null() {
            return String::new();
        }
        // SAFETY: an NSString; its bytes live as long as it does, and are copied here.
        unsafe {
            let c: *const std::ffi::c_char = msg_send![s, UTF8String];
            if c.is_null() { String::new() } else { std::ffi::CStr::from_ptr(c).to_string_lossy().into_owned() }
        }
    }

    /// On the main thread. `tell` is called there too.
    pub fn start(tell: impl Fn(Heard) + 'static) {
        cancel();
        let tell: Tell = Rc::new(tell);
        // An exception of Apple's audio code would end Tether.
        let began = objc2::exception::catch(AssertUnwindSafe(|| begin(&tell)));
        match began {
            Ok(Ok(())) => {}
            Ok(Err(news)) => tell(news),
            Err(_) => {
                cancel();
                tell(Heard::Failed("The microphone could not be started.".into()));
            }
        }
    }

    fn may_listen() -> Result<(), Heard> {
        let no = |what: &str| Heard::Failed(format!("Tether may not use {what}. You can allow it in System Settings, under Privacy & Security."));
        // SAFETY: documented class methods. macOS ends a program that asks without a reason in its
        // Info.plist, so that is looked at first. The blocks do nothing: the keys are held again.
        unsafe {
            let bundle: *mut AnyObject = msg_send![class!(NSBundle), mainBundle];
            for key in ["NSSpeechRecognitionUsageDescription", "NSMicrophoneUsageDescription"] {
                let why: *mut AnyObject = msg_send![bundle, objectForInfoDictionaryKey: &*string(key)];
                if why.is_null() {
                    return Err(Heard::Failed("This build of Tether cannot listen.".into()));
                }
            }
            let speech: isize = msg_send![class!(SFSpeechRecognizer), authorizationStatus];
            let audio = string("soun");
            let microphone: isize = msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: &*audio];
            if speech == NOT_ASKED || microphone == NOT_ASKED {
                if speech == NOT_ASKED {
                    let done = RcBlock::new(|_: isize| {});
                    let _: () = msg_send![class!(SFSpeechRecognizer), requestAuthorization: &*done];
                }
                if microphone == NOT_ASKED {
                    let done = RcBlock::new(|_: Bool| {});
                    let _: () = msg_send![class!(AVCaptureDevice), requestAccessForMediaType: &*audio, completionHandler: &*done];
                }
                return Err(Heard::Permission);
            }
            if speech != ALLOWED {
                return Err(no("speech recognition"));
            }
            if microphone != ALLOWED {
                return Err(no("the microphone"));
            }
        }
        Ok(())
    }

    /// For the person's language if this Mac understands it by itself, else for English.
    fn recogniser() -> Option<Retained<AnyObject>> {
        // SAFETY: documented initialisers; nil for a language that is not known.
        unsafe {
            let own: Retained<AnyObject> = msg_send![class!(NSLocale), currentLocale];
            let english: Retained<AnyObject> = msg_send![class!(NSLocale), localeWithLocaleIdentifier: &*string("en-US")];
            [own, english].into_iter().find_map(|locale| {
                let new: objc2::rc::Allocated<AnyObject> = msg_send![class!(SFSpeechRecognizer), alloc];
                let r: Option<Retained<AnyObject>> = msg_send![new, initWithLocale: &*locale];
                r.filter(|r| {
                    let (here, now): (bool, bool) = (msg_send![&**r, supportsOnDeviceRecognition], msg_send![&**r, isAvailable]);
                    here && now
                })
            })
        }
    }

    fn begin(tell: &Tell) -> Result<(), Heard> {
        may_listen()?;
        let Some(recogniser) = recogniser() else {
            return Err(Heard::Failed("This Mac cannot turn speech into words by itself yet. Turn on Dictation in System Settings, under Keyboard.".into()));
        };
        let turn = turn();
        // SAFETY: on the main thread, with the documented signatures. The blocks keep what they use.
        unsafe {
            let request: Retained<AnyObject> = msg_send![class!(SFSpeechAudioBufferRecognitionRequest), new];
            let _: () = msg_send![&*request, setShouldReportPartialResults: true];
            // Never through Apple's servers.
            let _: () = msg_send![&*request, setRequiresOnDeviceRecognition: true];
            let punctuation = objc2::sel!(setAddsPunctuation:);
            let has: bool = msg_send![&*request, respondsToSelector: punctuation];
            if has {
                let _: () = msg_send![&*request, setAddsPunctuation: true];
            }

            let engine: Retained<AnyObject> = msg_send![class!(AVAudioEngine), new];
            let input: Retained<AnyObject> = msg_send![&*engine, inputNode];
            let format: Retained<AnyObject> = msg_send![&*input, outputFormatForBus: 0usize];
            let (rate, channels): (f64, u32) = (msg_send![&*format, sampleRate], msg_send![&*format, channelCount]);
            if rate <= 0.0 || channels == 0 {
                return Err(Heard::Failed("No microphone was found.".into()));
            }
            let to = request.clone();
            let tap = RcBlock::new(move |buffer: *mut AnyObject, _when: *mut AnyObject| {
                let _: () = msg_send![&*to, appendAudioPCMBuffer: buffer];
            });
            let _: () = msg_send![&*input, installTapOnBus: 0usize, bufferSize: 1024u32, format: &*format, block: &*tap];

            let tell = Rc::clone(tell);
            let news = RcBlock::new(move |result: *mut AnyObject, error: *mut AnyObject| heard(turn, &tell, result, error));
            let task: Retained<AnyObject> = msg_send![&*recogniser, recognitionTaskWithRequest: &*request, resultHandler: &*news];
            TALK.with_borrow_mut(|t| t.1 = Some(Talk { _recogniser: recogniser.clone(), script: Script::default(), engine: engine.clone(), request, task, listening: true }));

            let _: () = msg_send![&*engine, prepare];
            let mut error: *mut AnyObject = std::ptr::null_mut();
            let on: bool = msg_send![&*engine, startAndReturnError: &raw mut error];
            if !on {
                cancel();
                return Err(Heard::Failed("The microphone could not be started.".into()));
            }
        }
        Ok(())
    }

    /// On the main thread, which is where the recogniser calls unless told otherwise.
    fn heard(turn: u64, tell: &Tell, result: *mut AnyObject, error: *mut AnyObject) {
        if TALK.with_borrow(|t| t.0 != turn || t.1.is_none()) {
            return;
        }
        // SAFETY: the two arguments are nil or what the documentation says, for the time of the call.
        let news = unsafe {
            if !result.is_null() {
                let best: *mut AnyObject = msg_send![result, bestTranscription];
                let words: *mut AnyObject = msg_send![best, formattedString];
                let meta = objc2::sel!(speechRecognitionMetadata);
                let has: bool = msg_send![result, respondsToSelector: meta];
                let meta: *mut AnyObject = if has { msg_send![result, speechRecognitionMetadata] } else { std::ptr::null_mut() };
                let part = text(words);
                let text = TALK.with_borrow_mut(|t| t.1.as_mut().map(|t| t.script.heard(&part, !meta.is_null()))).unwrap_or(part);
                Heard::Words { text, done: msg_send![result, isFinal] }
            } else {
                let why: *mut AnyObject = if error.is_null() { error } else { msg_send![error, localizedDescription] };
                Heard::Failed(text(why))
            }
        };
        if !matches!(news, Heard::Words { done: false, .. }) {
            close(false);
        }
        tell(news);
    }

    /// The keys were let go: what is left to recognise still comes.
    pub fn stop() {
        TALK.with_borrow_mut(|t| {
            if let Some(talk) = &mut t.1 {
                quiet(talk);
            }
        });
    }

    fn quiet(talk: &mut Talk) {
        if !std::mem::take(&mut talk.listening) {
            return;
        }
        // SAFETY: on the main thread, once, with the tap that `begin` made. A microphone that was
        // pulled out may make it throw; there is nothing left to stop then.
        let _ = objc2::exception::catch(AssertUnwindSafe(|| unsafe {
            let _: () = msg_send![&*talk.engine, stop];
            let input: Retained<AnyObject> = msg_send![&*talk.engine, inputNode];
            let _: () = msg_send![&*input, removeTapOnBus: 0usize];
        }));
        // SAFETY: as above.
        let _: () = unsafe { msg_send![&*talk.request, endAudio] };
    }

    /// Which talk this is; it changes when one ends.
    pub fn turn() -> u64 {
        TALK.with_borrow(|t| t.0)
    }

    pub fn busy() -> bool {
        TALK.with_borrow(|t| t.1.is_some())
    }

    /// Whether there was something to end.
    pub fn cancel() -> bool {
        close(true)
    }

    fn close(end: bool) -> bool {
        // Out of the cell first: ending a task may call back.
        let talk = TALK.with_borrow_mut(|t| {
            t.0 += 1;
            t.1.take()
        });
        let Some(mut talk) = talk else { return false };
        quiet(&mut talk);
        if end {
            // SAFETY: on the main thread, with its own task.
            let _: () = unsafe { msg_send![&*talk.task, cancel] };
        }
        true
    }

    /// The classes are there. For the tests: `class!` ends the program when one is missing.
    #[cfg(test)]
    pub fn known() -> bool {
        [c"SFSpeechRecognizer", c"SFSpeechAudioBufferRecognitionRequest", c"AVAudioEngine", c"AVCaptureDevice"].iter().all(|c| objc2::runtime::AnyClass::get(c).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: u64 = CONTROL | OPTION;

    /// Steps of 100 ms: the flags and the number of keys pressed so far.
    fn run(steps: &[(u64, u32)]) -> Vec<(usize, Act)> {
        let (mut hold, t) = (Hold::default(), Instant::now());
        steps.iter().enumerate().filter_map(|(i, &(flags, keys))| Some((i, hold.step(flags, keys, t + Duration::from_millis(100 * i as u64))?))).collect()
    }

    #[test]
    fn both_keys_held_alone_mean_talking() {
        assert_eq!(run(&[(0, 9), (BOTH, 9), (BOTH, 9), (BOTH, 9), (BOTH, 9), (BOTH, 9), (BOTH, 9), (0, 9)]), [(5, Act::Start), (7, Act::Stop)]);
        assert_eq!(run(&[(BOTH, 9), (BOTH, 9), (0, 9)]), [], "too short");
        assert_eq!(run(&[(CONTROL, 9); 9]), [], "one of them is not enough");
        assert_eq!(run(&[(BOTH | 0x100, 9); 5]), [(4, Act::Start)], "other bits say which side the key is on");
    }

    #[test]
    fn it_looks_seldom_only_while_nobody_is_there() {
        let mut hold = Hold::default();
        assert_eq!((hold.pause(3.0), hold.pause(600.0)), (EVERY, SELDOM));
        hold.step(BOTH, 9, Instant::now());
        assert_eq!(hold.pause(600.0), EVERY, "somebody talks for long");
    }

    #[test]
    fn a_key_combination_is_not_talking() {
        assert_eq!(run(&[(BOTH, 9), (BOTH, 10), (BOTH, 10), (BOTH, 10), (BOTH, 10), (BOTH, 10), (0, 10)]), []);
        assert_eq!(run(&[(BOTH | COMMAND, 9); 9]), []);
        assert_eq!(run(&[(BOTH, 9), (BOTH, 9), (BOTH, 9), (BOTH, 9), (BOTH, 9), (BOTH, 10), (BOTH, 10), (0, 10)]), [(4, Act::Start), (5, Act::Cancel)]);
    }

    #[test]
    fn a_pause_loses_nothing_that_was_said() {
        let mut s = Script::default();
        let all: Vec<String> = [("fix", false), ("Fix the login", true), ("and", false), ("and run", false), ("And run the tests", true), ("", false)].iter().map(|(t, e)| s.heard(t, *e)).collect();
        assert_eq!(all[1..4], ["Fix the login", "Fix the login and", "Fix the login and run"]);
        assert_eq!(all[5], "Fix the login And run the tests");
        let mut s = Script::default();
        s.heard("Fix the login", true);
        assert_eq!(s.heard("Fix the login and run", true), "Fix the login and run", "it went on instead of beginning again");
        assert_eq!(Script::default().heard("wrong word", false), "wrong word");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_has_what_it_takes() {
        assert!(mac::known());
    }
}
