//! Records what the user does and turns it into steps.

use crate::{
    capture::desktop::grab,
    flow::*,
    keys::{Combo, VK_ENTER, VK_TAB, modifier_of},
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, GetKeyboardLayout, ToUnicodeEx},
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Debug)]
pub enum Raw {
    Press {
        button: Button,
        at: (i32, i32),
        picture: Option<image::RgbaImage>,
    },
    Release {
        button: Button,
        at: (i32, i32),
    },
    Wheel {
        notches: i32,
        sideways: bool,
    },
    /// `text` is what the key would type, if anything.
    Key {
        vk: u16,
        down: bool,
        text: Option<char>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Remember what was clicked (a picture) instead of where.
    pub pictures: bool,
    /// Keep the pauses.
    pub timing: bool,
}

type Events = Arc<Mutex<Vec<(Duration, Raw)>>>;

pub struct Recording {
    pub started: Instant,
    events: Events,
    thread: u32,
    join: Option<JoinHandle<()>>,
}

struct Hooked {
    events: Events,
    started: Instant,
    pictures: bool,
}

thread_local!(static HOOKED: RefCell<Option<Hooked>> = const { RefCell::new(None) });

impl Recording {
    pub fn start(pictures: bool) -> Result<Self, String> {
        let events: Events = Arc::default();
        let started = Instant::now();
        let hooked = Hooked {
            events: events.clone(),
            started,
            pictures,
        };
        let (ready, wait) = mpsc::channel();
        let join = std::thread::spawn(move || unsafe {
            HOOKED.with(|h| *h.borrow_mut() = Some(hooked));
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0);
            let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), None, 0);
            let _ = ready.send((mouse.is_ok() && keys.is_ok()).then(|| GetCurrentThreadId()));
            if mouse.is_ok() && keys.is_ok() {
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    DispatchMessageW(&message);
                }
            }
            for hook in [mouse, keys].into_iter().flatten() {
                let _ = UnhookWindowsHookEx(hook);
            }
        });
        let thread = wait
            .recv()
            .ok()
            .flatten()
            .ok_or("Windows did not allow recording. A security program may be blocking it.")?;
        Ok(Self {
            started,
            events,
            thread,
            join: Some(join),
        })
    }

    pub fn count(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    pub fn finish(mut self) -> Vec<(Duration, Raw)> {
        self.end();
        std::mem::take(&mut self.events.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn end(&mut self) {
        if let Some(join) = self.join.take() {
            unsafe {
                let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = join.join();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.end();
    }
}

fn is_ours(window: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

fn push(event: impl FnOnce(&Hooked) -> Raw) {
    HOOKED.with(|h| {
        if let Some(h) = h.borrow().as_ref() {
            let at = h.started.elapsed();
            let event = event(h);
            h.events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((at, event));
        }
    });
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: Windows passes a valid MSLLHOOKSTRUCT when code >= 0.
        let info = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let at = (info.pt.x, info.pt.y);
        let delta = i32::from((info.mouseData >> 16) as i16);
        let ours = || is_ours(unsafe { WindowFromPoint(info.pt) });
        let button = match wp.0 as u32 {
            WM_LBUTTONDOWN | WM_LBUTTONUP => Some(Button::Left),
            WM_RBUTTONDOWN | WM_RBUTTONUP => Some(Button::Right),
            WM_MBUTTONDOWN | WM_MBUTTONUP => Some(Button::Middle),
            _ => None,
        };
        match (wp.0 as u32, button) {
            (WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN, Some(button)) if !ours() => {
                // Taken before the program sees the click, so buttons are not pressed in yet.
                push(|h| Raw::Press {
                    button,
                    at,
                    picture: h.pictures.then(|| picture_around(at)).flatten(),
                });
            }
            (WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP, Some(button)) if !ours() => {
                push(|_| Raw::Release { button, at });
            }
            (WM_MOUSEWHEEL, _) if !ours() => {
                push(|_| Raw::Wheel {
                    notches: -delta / 120,
                    sideways: false,
                });
            }
            (WM_MOUSEHWHEEL, _) if !ours() => {
                push(|_| Raw::Wheel {
                    notches: delta / 120,
                    sideways: true,
                });
            }
            _ => {}
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: Windows passes a valid KBDLLHOOKSTRUCT when code >= 0.
        let info = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let vk = info.vkCode as u16;
        // VK_PACKET carries characters sent by other programs.
        if vk != 0xE7 && !is_ours(unsafe { GetForegroundWindow() }) {
            let text = if down { typed(vk, info.scanCode) } else { None };
            push(|_| Raw::Key { vk, down, text });
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// The character a key types with the current layout and modifiers.
fn typed(vk: u16, scan: u32) -> Option<char> {
    unsafe {
        let held = |vk: i32| GetAsyncKeyState(vk) < 0;
        let (ctrl, alt) = (held(0x11), held(0x12));
        // Ctrl and Alt together are AltGr, which does type characters.
        if ctrl != alt || held(0x5B) || held(0x5C) {
            return None;
        }
        let mut state = [0u8; 256];
        for vk in [0x10, 0x11, 0x12] {
            state[vk as usize] = if held(vk) { 0x80 } else { 0 };
        }
        state[0x14] = (GetKeyState(0x14) & 1) as u8;
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None));
        let mut out = [0u16; 8];
        // Flag 4: look without disturbing accents the user is composing.
        let n = ToUnicodeEx(u32::from(vk), scan, &state, &mut out, 4, Some(layout));
        if n < 1 {
            return None;
        }
        char::decode_utf16(out[..n as usize].iter().copied())
            .next()?
            .ok()
            .filter(|c| !c.is_control())
    }
}

/// A part of the screen around a click with enough detail to be found again.
fn picture_around((x, y): (i32, i32)) -> Option<image::RgbaImage> {
    [(110, 44), (220, 100)].into_iter().find_map(|(w, h)| {
        // The far edge of the desktop may clip it, moving the center; rare enough to skip.
        let frame = grab(Some((x - w / 2, y - h / 2, w, h))).ok()?;
        if (frame.w as i32, frame.h as i32) != (w, h) {
            return None;
        }
        let gray: Vec<f64> = frame
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| f64::from(p[0]) * 0.11 + f64::from(p[1]) * 0.59 + f64::from(p[2]) * 0.3)
            .collect();
        let mean = gray.iter().sum::<f64>() / gray.len() as f64;
        let spread =
            (gray.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / gray.len() as f64).sqrt();
        (spread > 8.0).then(|| frame.crop(frame.x, frame.y, w, h))
    })
}

/// Turns recorded input into readable steps. Pictures are added to the flow.
pub fn to_steps(
    events: Vec<(Duration, Raw)>,
    options: Options,
    stop_key: Combo,
    flow: &mut Flow,
) -> Vec<Step> {
    let mut out = Builder {
        steps: Vec::new(),
        text: String::new(),
        last: Duration::ZERO,
        options,
    };
    let mut held = Combo::default();
    #[expect(clippy::type_complexity)]
    let mut pressed: Option<(Button, (i32, i32), Duration, Option<image::RgbaImage>)> = None;
    let mut last_click: Option<(Button, (i32, i32), Duration)> = None;
    if let Some((first, _)) = events.first() {
        out.last = *first;
    }
    for (at, event) in events {
        match event {
            Raw::Press {
                button,
                at: place,
                picture,
            } => {
                out.pause(at);
                pressed = Some((button, place, at, picture));
            }
            Raw::Release { button, at: place } => {
                let Some((_, start, since, picture)) = pressed.take().filter(|p| p.0 == button)
                else {
                    continue;
                };
                let moved = (place.0 - start.0).abs().max((place.1 - start.1).abs());
                if moved > 8 && button == Button::Left {
                    out.flush();
                    out.steps.push(
                        Action::Drag {
                            from: point(start),
                            to: point(place),
                            seconds: format!("{:.1}", (at - since).as_secs_f32().clamp(0.2, 5.0)),
                            wait: "10".to_owned(),
                        }
                        .into(),
                    );
                    last_click = None;
                } else {
                    let double = last_click.is_some_and(|(b, p, t)| {
                        b == button
                            && since.saturating_sub(t) < Duration::from_millis(450)
                            && (p.0 - start.0).abs().max((p.1 - start.1).abs()) <= 4
                    });
                    if double
                        && let Some(Step {
                            action: Action::Click { kind, .. },
                            ..
                        }) = out.steps.last_mut()
                        && *kind == ClickKind::Single
                    {
                        *kind = ClickKind::Double;
                        last_click = None;
                    } else {
                        out.flush();
                        let target = picture
                            .and_then(|p| picture_target(p, flow))
                            .unwrap_or(point(start));
                        out.steps.push(
                            Action::Click {
                                target,
                                button,
                                kind: ClickKind::Single,
                                times: "1".to_owned(),
                                wait: "10".to_owned(),
                            }
                            .into(),
                        );
                        last_click = Some((button, start, at));
                    }
                }
                out.last = at;
            }
            Raw::Wheel { notches: 0, .. } => {}
            Raw::Wheel { notches, sideways } => {
                let quick = at.saturating_sub(out.last) < Duration::from_millis(600);
                if quick
                    && out.text.is_empty()
                    && let Some(Step {
                        action:
                            Action::Scroll {
                                amount,
                                sideways: s,
                            },
                        ..
                    }) = out.steps.last_mut()
                    && *s == sideways
                    && let Ok(sum) = amount.parse::<i32>()
                    && (sum > 0) == (notches > 0)
                {
                    *amount = (sum + notches).to_string();
                } else {
                    out.pause(at);
                    out.flush();
                    out.steps.push(
                        Action::Scroll {
                            amount: notches.to_string(),
                            sideways,
                        }
                        .into(),
                    );
                }
                out.last = at;
            }
            Raw::Key { vk, down, text } => {
                if let Some(modifier) = modifier_of(vk) {
                    match modifier {
                        0x11 => held.ctrl = down,
                        0x12 => held.alt = down,
                        0x10 => held.shift = down,
                        _ => held.win = down,
                    }
                    continue;
                }
                let combo = Combo { vk, ..held };
                if !down || combo == stop_key {
                    continue;
                }
                if let Some(c) = text {
                    if out.text.is_empty() {
                        out.pause(at);
                    }
                    out.text.push(c);
                } else if vk == 0x08 && held == Combo::default() && out.text.pop().is_some() {
                    // A corrected typo never happened.
                } else {
                    // Shift alone does not change what Enter or Tab do in most places,
                    // but Shift+Tab and Shift+Enter matter; keep it.
                    if out.text.is_empty() {
                        out.pause(at);
                    }
                    let plain = held == Combo::default();
                    if plain && vk == VK_ENTER && out.text.contains(' ') {
                        out.text.push('\n');
                    } else {
                        out.key(combo, plain && vk != VK_ENTER && vk != VK_TAB);
                    }
                }
                out.last = at;
            }
        }
    }
    out.flush();
    out.steps
}

struct Builder {
    steps: Vec<Step>,
    /// Typed text not yet turned into a step.
    text: String,
    last: Duration,
    options: Options,
}

impl Builder {
    fn flush(&mut self) {
        if !self.text.is_empty() {
            let text = std::mem::take(&mut self.text).replace('{', "{\"{\"}");
            self.steps.push(
                Action::Type {
                    text,
                    paste: false,
                    delay: String::new(),
                }
                .into(),
            );
        }
    }

    fn pause(&mut self, at: Duration) {
        let gap = at.saturating_sub(self.last).as_secs_f32();
        if self.options.timing && gap >= 0.3 {
            self.flush();
            if !self.steps.is_empty() {
                let seconds = format!("{:.1}", gap).trim_end_matches(".0").to_owned();
                self.steps.push(
                    Action::Wait {
                        seconds,
                        up_to: String::new(),
                    }
                    .into(),
                );
            }
        }
    }

    fn key(&mut self, keys: Combo, merge: bool) {
        self.flush();
        if merge
            && let Some(Step {
                action: Action::Keys { keys: k, times, .. },
                ..
            }) = self.steps.last_mut()
            && *k == keys
            && let Ok(n) = times.parse::<u32>()
        {
            *times = (n + 1).to_string();
            return;
        }
        self.steps.push(
            Action::Keys {
                keys,
                kind: KeyKind::Press,
                times: "1".to_owned(),
            }
            .into(),
        );
    }
}

fn point((x, y): (i32, i32)) -> Target {
    Target::Point {
        x: x.to_string(),
        y: y.to_string(),
        window: false,
    }
}

fn picture_target(picture: image::RgbaImage, flow: &mut Flow) -> Option<Target> {
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
    let name = format!("Click {}", flow.images.len() + 1);
    let image = flow.add_image(name, png.into_inner());
    // The button may look a little different while the mouse is over it.
    let look = Look {
        image,
        strict: 0.75,
        ..Look::default()
    };
    Some(Target::Image { look, dx: 0, dy: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(events: Vec<(u64, Raw)>, options: Options) -> (Vec<String>, Flow) {
        let mut flow = Flow::new("r");
        let events = events
            .into_iter()
            .map(|(ms, e)| (Duration::from_millis(ms), e))
            .collect();
        let steps = to_steps(events, options, Combo::key(0x78), &mut flow);
        let text = steps
            .iter()
            .map(|s| {
                plain(&describe(&s.action, &|_| None), &|id| {
                    Some(flow.images[id].name.clone())
                })
            })
            .collect();
        (text, flow)
    }

    const EXACT: Options = Options {
        pictures: false,
        timing: true,
    };

    fn press(x: i32, y: i32) -> Raw {
        Raw::Press {
            button: Button::Left,
            at: (x, y),
            picture: None,
        }
    }
    fn release(x: i32, y: i32) -> Raw {
        Raw::Release {
            button: Button::Left,
            at: (x, y),
        }
    }
    fn key(vk: u16, text: Option<char>) -> Raw {
        Raw::Key {
            vk,
            down: true,
            text,
        }
    }

    #[test]
    fn clicks_drags_and_pauses() {
        let (steps, _) = record(
            vec![
                (100, press(10, 20)),
                (180, release(11, 20)),
                (1180, press(50, 60)),
                (1200, release(50, 60)),
                (1350, press(51, 60)),
                (1400, release(51, 60)),
                (1500, press(0, 0)),
                (2500, release(300, 0)),
                (
                    2600,
                    Raw::Wheel {
                        notches: 1,
                        sideways: false,
                    },
                ),
                (
                    2700,
                    Raw::Wheel {
                        notches: 2,
                        sideways: false,
                    },
                ),
            ],
            EXACT,
        );
        assert_eq!(
            steps,
            [
                "Click at 10, 20",
                "Wait 1 s",
                "Double-click at 50, 60",
                "Drag from 0, 0 to 300, 0",
                "Scroll down 3 notches",
            ]
        );
    }

    #[test]
    fn typing_becomes_text_and_shortcuts() {
        let ctrl = |down| Raw::Key {
            vk: 0xA2,
            down,
            text: None,
        };
        let (steps, _) = record(
            vec![
                (0, key(0x48, Some('H'))),
                (100, key(0x49, Some('i'))),
                (150, key(0x58, Some('x'))),
                (200, key(0x08, None)),
                (250, key(0x09, None)),
                (300, key(0x26, None)),
                (320, key(0x26, None)),
                (350, ctrl(true)),
                (360, key(0x53, None)),
                (370, ctrl(false)),
                (400, key(0x78, None)),
            ],
            EXACT,
        );
        assert_eq!(
            steps,
            ["Type Hi", "Press Tab", "Press Up 2 times", "Press Ctrl+S"]
        );
    }

    #[test]
    fn pictures_are_kept_in_the_flow() {
        let picture =
            image::RgbaImage::from_fn(30, 20, |x, y| image::Rgba([(x * y) as u8, 0, 0, 255]));
        let options = Options {
            pictures: true,
            timing: false,
        };
        let events = vec![
            (
                0,
                Raw::Press {
                    button: Button::Left,
                    at: (5, 5),
                    picture: Some(picture),
                },
            ),
            (50, release(5, 5)),
            (5000, press(9, 9)),
            (5050, release(9, 9)),
        ];
        let (steps, flow) = record(events, options);
        assert_eq!(steps, ["Click Click 1", "Click at 9, 9"]);
        assert_eq!(flow.images.len(), 1);
    }

    #[test]
    fn braces_are_typed_literally() {
        let mut flow = Flow::new("r");
        let steps = to_steps(
            vec![
                (Duration::ZERO, key(0xDB, Some('{'))),
                (Duration::ZERO, key(0x41, Some('a'))),
            ],
            EXACT,
            Combo::default(),
            &mut flow,
        );
        let Action::Type { text, .. } = &steps[0].action else {
            panic!()
        };
        assert_eq!(crate::expr::render(text, &|_| None).unwrap(), "{a");
    }
}
