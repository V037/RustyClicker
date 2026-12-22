//! The real computer.

use super::{clipboard, elevation, http, service, wide};
use crate::{
    capture::desktop::{Frame, grab},
    flow::{Area, Button, Sound, WindowOp},
    keys::is_extended,
    matching::bgra_to_gray,
    ocr::FastOcr,
    run::{Hit, Host, Picture, Rect, Res, WindowInfo, Word},
};
use std::{
    io::Read,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, GetLastError, HWND, LPARAM, POINT, RECT, SetLastError},
        Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
                MonitorFromPoint,
            },
        },
        Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT},
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::{Input::KeyboardAndMouse::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::{BOOL, PCWSTR, PWSTR, w},
};

/// Worker threads for image search; set from the settings.
pub static MATCH_THREADS: AtomicUsize = AtomicUsize::new(4);

#[derive(Default)]
pub struct SystemHost {
    ocr: Option<FastOcr>,
    gray: Vec<u8>,
    /// When and for which window the "is it out of reach?" question was last answered.
    checked: Option<(Instant, isize)>,
}

const OUT_OF_REACH: &str = "The program you are automating runs as administrator, so Windows \
    ignores clicks and keys from RustyClicker. Restart RustyClicker as administrator in Settings.";

impl SystemHost {
    fn send(&mut self, inputs: &[INPUT], window: HWND) -> Res {
        // Windows reports success even when it throws the input away, so look first.
        let id = window.0 as isize;
        let fresh = self
            .checked
            .is_some_and(|(at, w)| w == id && at.elapsed() < Duration::from_secs(1));
        if !fresh {
            if id != 0 && elevation::blocks_us(window) {
                return Err(OUT_OF_REACH.to_owned());
            }
            self.checked = Some((Instant::now(), id));
        }
        super::let_window_catch_up(window);
        unsafe { SetLastError(ERROR_SUCCESS) };
        let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        let code = unsafe { GetLastError() }.0;
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err(format!(
                "Windows blocked the input (error {code}). This happens on the lock screen, on \
                 administrator prompts, or when a security program or anti-cheat steps in."
            ))
        }
    }

    fn mouse(&mut self, flags: MOUSE_EVENT_FLAGS, data: i32) -> Res {
        let window = unsafe {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            WindowFromPoint(at)
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    mouseData: data as u32,
                    ..Default::default()
                },
            },
        };
        self.send(&[input], window)
    }

    /// `None` if the area does not exist (no active window).
    fn capture(&self, area: Area) -> Res<Frame> {
        let rect = match area {
            Area::Everywhere => None,
            Area::Rect { x, y, w, h } => Some((x, y, w, h)),
            Area::Window => {
                let (_, r) = active_window().ok_or("There is no active window")?;
                Some((r.x, r.y, r.w, r.h))
            }
        };
        grab(rect).map_err(|e| match rect {
            Some(_) => "The chosen area is not on the screen".to_owned(),
            None => e.to_string(),
        })
    }
}

fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// Do the colors agree, not just light and dark? Averages the difference over all pixels.
fn same_colors(picture: &Picture, frame: &Frame, x: u32, y: u32) -> bool {
    let (w, h) = (
        picture.template.width as usize,
        picture.template.height as usize,
    );
    let mut difference = 0u64;
    for row in 0..h {
        let at = ((y as usize + row) * frame.w as usize + x as usize) * 4;
        let screen = frame.bgra[at..at + w * 4].as_chunks::<4>().0;
        let wanted = picture.rgb[row * w * 3..(row + 1) * w * 3]
            .as_chunks::<3>()
            .0;
        for (s, p) in screen.iter().zip(wanted) {
            difference += u64::from(s[2].abs_diff(p[0]))
                + u64::from(s[1].abs_diff(p[1]))
                + u64::from(s[0].abs_diff(p[2]));
        }
    }
    difference < (w * h) as u64 * 3 * 18
}

/// Searches one captured frame.
pub fn search(
    frame: &Frame,
    gray: &mut Vec<u8>,
    picture: &Picture,
    strict: f32,
    color: bool,
    all: bool,
    stop: &AtomicBool,
) -> Res<Vec<Hit>> {
    bgra_to_gray(&frame.bgra, frame.w, frame.h, gray).map_err(|e| e.to_string())?;
    let threads = MATCH_THREADS.load(Ordering::Relaxed);
    let mut hits = picture
        .template
        .find_all(gray, frame.w, frame.h, strict, Some(stop), threads)
        .map_err(|e| e.to_string())?;
    if color {
        hits.retain(|hit| same_colors(picture, frame, hit.x, hit.y));
    }
    hits.truncate(if all { 500 } else { 1 });
    Ok(hits
        .into_iter()
        .map(|hit| Hit {
            rect: Rect::new(
                frame.x + hit.x as i32,
                frame.y + hit.y as i32,
                hit.width as i32,
                hit.height as i32,
            ),
            score: hit.score,
        })
        .collect())
}

impl Host for SystemHost {
    fn cursor(&mut self) -> Res<(i32, i32)> {
        let mut at = POINT::default();
        unsafe { GetCursorPos(&mut at) }
            .map_err(|_| "Windows does not tell where the mouse is (locked screen?)".to_owned())?;
        Ok((at.x, at.y))
    }

    fn move_to(&mut self, x: i32, y: i32) -> Res {
        unsafe { SetCursorPos(x, y) }
            .map_err(|_| "Windows does not let the mouse move (locked screen?)".to_owned())
    }

    fn button(&mut self, button: Button, down: bool) -> Res {
        self.mouse(
            match (button, down) {
                (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
                (Button::Left, false) => MOUSEEVENTF_LEFTUP,
                (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
                (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
                (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
                (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
            },
            0,
        )
    }

    fn scroll(&mut self, notches: i32, sideways: bool) -> Res {
        // Positive is away from the user for the wheel, but to the right for tilting.
        let (flags, delta) = if sideways {
            (MOUSEEVENTF_HWHEEL, notches * 120)
        } else {
            (MOUSEEVENTF_WHEEL, -notches * 120)
        };
        self.mouse(flags, delta)
    }

    fn key(&mut self, vk: u16, down: bool) -> Res {
        match (vk, down) {
            (1, down) => return self.button(Button::Left, down),
            (2, down) => return self.button(Button::Right, down),
            (4, down) => return self.button(Button::Middle, down),
            (5 | 6, true) => return self.mouse(MOUSEEVENTF_XDOWN, i32::from(vk) - 4),
            (5 | 6, false) => return self.mouse(MOUSEEVENTF_XUP, i32::from(vk) - 4),
            _ => {}
        }
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        if is_extended(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        // Games read the scan code, everything else the key code; send both.
        let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16;
        self.send(&[key_input(vk, scan, flags)], unsafe {
            GetForegroundWindow()
        })
    }

    fn type_char(&mut self, c: char) -> Res {
        let mut units = [0; 2];
        let mut inputs = Vec::with_capacity(4);
        for &mut unit in c.encode_utf16(&mut units) {
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE));
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        self.send(&inputs, unsafe { GetForegroundWindow() })
    }

    fn key_held(&mut self, vk: u16) -> bool {
        unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
    }

    fn is_corner(&mut self, x: i32, y: i32) -> bool {
        unsafe {
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return false;
            }
            let r = info.rcMonitor;
            let (left, right) = (x <= r.left, x >= r.right - 1);
            let (top, bottom) = (y <= r.top, y >= r.bottom - 1);
            if !(left || right) || !(top || bottom) {
                return false;
            }
            // Where two monitors meet, a "corner" is just a place the mouse passes through.
            let beyond =
                |x, y| !MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL).is_invalid();
            !(beyond(if left { r.left - 1 } else { r.right }, y)
                || beyond(x, if top { r.top - 1 } else { r.bottom }))
        }
    }

    fn find_image(
        &mut self,
        picture: &Picture,
        strict: f32,
        color: bool,
        area: Area,
        all: bool,
        stop: &AtomicBool,
    ) -> Res<Vec<Hit>> {
        let frame = self.capture(area)?;
        search(&frame, &mut self.gray, picture, strict, color, all, stop)
    }

    fn read_text(&mut self, area: Area) -> Res<(String, Vec<Word>)> {
        let frame = self.capture(area)?;
        if self.ocr.is_none() {
            self.ocr = Some(FastOcr::new().map_err(|_| {
                "Windows has no text recognition for your language. Add a language with \
                 \"Optical character recognition\" in Windows Settings > Language."
                    .to_owned()
            })?);
        }
        let ocr = self.ocr.as_ref().expect("just created");
        // Screen text is small for the recognizer; doubling it reads far better.
        let zoom = if frame.w.max(frame.h) <= 2600 && frame.w * frame.h <= 2_000_000 {
            2
        } else {
            1
        };
        let (pixels, w, h) = enlarge(&frame, zoom);
        let lines = ocr
            .recognize_lines(&pixels, w, h)
            .map_err(|e| e.to_string())?;
        let zoom = zoom as i32;
        let mut text = String::new();
        let mut words = Vec::new();
        for (i, line) in lines.into_iter().enumerate() {
            if i > 0 {
                text.push('\n');
            }
            for (j, word) in line.into_iter().enumerate() {
                if j > 0 {
                    text.push(' ');
                }
                text.push_str(&word.text);
                words.push(Word {
                    text: word.text,
                    rect: Rect::new(
                        frame.x + word.x / zoom,
                        frame.y + word.y / zoom,
                        word.width / zoom,
                        word.height / zoom,
                    ),
                });
            }
        }
        Ok((text, words))
    }

    fn pixel(&mut self, x: i32, y: i32) -> Res<[u8; 3]> {
        grab(Some((x, y, 1, 1)))
            .ok()
            .and_then(|frame| frame.rgb(x, y))
            .ok_or_else(|| format!("The point {x}, {y} is not on the screen"))
    }

    fn find_color(&mut self, rgb: [u8; 3], tolerance: u8, area: Area) -> Res<Option<(i32, i32)>> {
        let frame = self.capture(area)?;
        let [r, g, b] = rgb;
        let at = frame.bgra.as_chunks::<4>().0.iter().position(|p| {
            p[2].abs_diff(r) <= tolerance
                && p[1].abs_diff(g) <= tolerance
                && p[0].abs_diff(b) <= tolerance
        });
        Ok(at.map(|i| {
            (
                frame.x + (i % frame.w as usize) as i32,
                frame.y + (i / frame.w as usize) as i32,
            )
        }))
    }

    fn screenshot(&mut self, area: Area, path: &str) -> Res {
        let frame = self.capture(area)?;
        let image = frame.crop(frame.x, frame.y, frame.w as i32, frame.h as i32);
        // JPEG has no transparency.
        image::DynamicImage::ImageRgba8(image)
            .to_rgb8()
            .save(path)
            .map_err(|e| format!("Could not save the screenshot to {path}: {e}"))
    }

    fn windows(&mut self) -> Vec<WindowInfo> {
        list_windows()
    }

    fn active_window(&mut self) -> Option<(WindowInfo, Rect)> {
        active_window()
    }

    fn window_op(&mut self, id: isize, op: WindowOp) -> Res {
        let hwnd = HWND(id as *mut _);
        unsafe {
            match op {
                WindowOp::Focus => {
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    // Windows only lets the program that got the last input switch windows;
                    // an empty mouse movement counts.
                    let nudge = INPUT {
                        r#type: INPUT_MOUSE,
                        ..Default::default()
                    };
                    SendInput(&[nudge], size_of::<INPUT>() as i32);
                    let _ = SetForegroundWindow(hwnd);
                    let started = Instant::now();
                    while GetForegroundWindow() != hwnd {
                        if started.elapsed() > Duration::from_millis(700) {
                            return Err(
                                "Windows did not let the window come to the front".to_owned()
                            );
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
                WindowOp::Minimize => {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
                WindowOp::Maximize => {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                }
                WindowOp::Restore => {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                WindowOp::Close => {
                    PostMessageW(Some(hwnd), WM_CLOSE, Default::default(), Default::default())
                        .map_err(|_| "Windows did not let the window be closed".to_owned())?
                }
                WindowOp::Place { x, y, w, h } => {
                    if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    // Windows adds invisible borders; ask for a bit more so the visible part fits.
                    let (outer, seen) = (window_rect(hwnd), visible_rect(hwnd));
                    let (dl, dt) = (seen.x - outer.x, seen.y - outer.y);
                    SetWindowPos(
                        hwnd,
                        None,
                        x - dl,
                        y - dt,
                        w + outer.w - seen.w,
                        h + outer.h - seen.h,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                    .map_err(|_| "Windows did not let the window be moved".to_owned())?;
                }
            }
        }
        Ok(())
    }

    fn clipboard(&mut self) -> Res<String> {
        clipboard::get()
    }

    fn set_clipboard(&mut self, text: &str) -> Res {
        clipboard::set(text)
    }

    fn open(&mut self, what: &str, args: &str) -> Res {
        let (file, args) = (wide(what), wide(args));
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(file.as_ptr()),
                PCWSTR(args.as_ptr()),
                None,
                SW_SHOWNORMAL,
            )
        };
        match result.0 as isize {
            code if code > 32 => Ok(()),
            2 | 3 => Err(format!("Windows cannot find \"{what}\"")),
            5 => Err(format!("Windows does not allow to open \"{what}\"")),
            31 => Err(format!("No program is set up to open \"{what}\"")),
            code => Err(format!("Could not open \"{what}\" (error {code})")),
        }
    }

    fn command(&mut self, command: &str, stop: &AtomicBool) -> Res<String> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new("cmd")
            .args(["/D", "/S", "/C"])
            // /S removes exactly the outer quotes, so inner ones survive.
            .raw_arg(format!("\"{command}\""))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Could not run the command: {e}"))?;
        // Read on other threads: a full pipe would block the command forever.
        let reader = |mut pipe: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                bytes
            })
        };
        let out = reader(Box::new(child.stdout.take().expect("piped")));
        let err = reader(Box::new(child.stderr.take().expect("piped")));
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if stop.load(Ordering::Acquire) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(String::new());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => return Err(format!("Could not run the command: {e}")),
            }
        };
        let text = console_text(&out.join().unwrap_or_default());
        if status.success() {
            return Ok(text);
        }
        let errors = console_text(&err.join().unwrap_or_default());
        let reason = if errors.trim().is_empty() {
            &text
        } else {
            &errors
        };
        let reason = reason
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_owned();
        Err(format!(
            "The command failed (code {}). {reason}",
            status.code().unwrap_or(-1)
        )
        .trim_end()
        .to_owned())
    }

    fn http(&mut self, method: &str, url: &str, body: &str) -> Res<(u16, String)> {
        http::request(method, url, body)
    }

    fn notify(&mut self, title: &str, text: &str) {
        service::notify(title, text);
    }

    fn sound(&mut self, sound: Sound) {
        let alias = match sound {
            Sound::Done => w!("SystemAsterisk"),
            Sound::Alert => w!("SystemExclamation"),
            Sound::Error => w!("SystemHand"),
        };
        unsafe {
            let _ = PlaySoundW(alias, None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
        }
    }
}

/// Programs print in the console's old code page unless they know better.
fn console_text(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    unsafe {
        let len = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        let mut units = vec![0; len.max(0) as usize];
        MultiByteToWideChar(
            CP_OEMCP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut units),
        );
        String::from_utf16_lossy(&units)
    }
}

fn enlarge(frame: &Frame, zoom: u32) -> (Vec<u8>, u32, u32) {
    if zoom == 1 {
        return (frame.bgra.clone(), frame.w, frame.h);
    }
    let image = image::RgbaImage::from_raw(frame.w, frame.h, frame.bgra.clone())
        .expect("a frame is always width x height x 4");
    let (w, h) = (frame.w * zoom, frame.h * zoom);
    let big = image::imageops::resize(&image, w, h, image::imageops::FilterType::Triangle);
    (big.into_raw(), w, h)
}

// ---------------------------------------------------------------- windows

fn window_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

/// Without the invisible resize borders of Windows 10 and later.
fn visible_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if ok.is_err() {
        return window_rect(hwnd);
    }
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn window_info(hwnd: HWND, active: HWND) -> WindowInfo {
    let mut title = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut title) }.max(0) as usize;
    WindowInfo {
        id: hwnd.0 as isize,
        title: String::from_utf16_lossy(&title[..len]),
        program: program_of(hwnd),
        active: hwnd == active,
    }
}

fn program_of(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = windows::Win32::Foundation::CloseHandle(process);
        if ok.is_err() {
            return String::new();
        }
        let path = String::from_utf16_lossy(&path[..len as usize]);
        path.rsplit('\\').next().unwrap_or("").to_owned()
    }
}

fn active_window() -> Option<(WindowInfo, Rect)> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then(|| (window_info(hwnd, hwnd), visible_rect(hwnd)))
}

/// The windows a user would recognize, front to back.
pub fn list_windows() -> Vec<WindowInfo> {
    unsafe extern "system" fn add(hwnd: HWND, list: LPARAM) -> BOOL {
        unsafe {
            // SAFETY: `list` is the vector below, alive during EnumWindows.
            let list = &mut *(list.0 as *mut Vec<HWND>);
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let tool = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if IsWindowVisible(hwnd).as_bool()
                && GetWindowTextLengthW(hwnd) > 0
                && cloaked == 0
                && !tool
                && Some(hwnd) != super::main_window()
            {
                list.push(hwnd);
            }
            true.into()
        }
    }
    let mut handles: Vec<HWND> = Vec::new();
    let active = unsafe {
        let _ = EnumWindows(Some(add), LPARAM((&raw mut handles) as isize));
        GetForegroundWindow()
    };
    handles
        .into_iter()
        .map(|hwnd| window_info(hwnd, active))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white picture with a colored, textured square at (x, y).
    fn frame_with(squares: &[(u32, u32, [u8; 3])]) -> Frame {
        let (w, h) = (300u32, 200u32);
        let mut frame = Frame {
            x: -100,
            y: 50,
            w,
            h,
            bgra: vec![255; (w * h * 4) as usize],
        };
        for &(x, y, [r, g, b]) in squares {
            for dy in 0..20 {
                for dx in 0..20 {
                    let at = (((y + dy) * w + x + dx) * 4) as usize;
                    let bright = (dx * 7 + dy * 13) % 5 < 2;
                    let c = if bright { [240; 3] } else { [b, g, r] };
                    frame.bgra[at..at + 3].copy_from_slice(&c);
                }
            }
        }
        frame
    }

    #[test]
    fn color_check_tells_red_from_green() {
        // Red and green chosen to be equally bright: the gray matcher cannot tell them apart.
        let (red, green) = ([200, 40, 40], [40, 122, 40]);
        let source = frame_with(&[(10, 10, red)]);
        let mut png = std::io::Cursor::new(Vec::new());
        source
            .crop(source.x + 8, source.y + 8, 24, 24)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let picture = Picture::new("red", &png.into_inner()).unwrap();
        let screen = frame_with(&[(40, 30, green), (200, 120, red)]);
        let stop = AtomicBool::new(false);
        let find = |color, all| {
            search(&screen, &mut Vec::new(), &picture, 0.85, color, all, &stop).unwrap()
        };
        assert_eq!(find(false, true).len(), 2);
        let hits = find(true, false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rect, Rect::new(-100 + 198, 50 + 118, 24, 24));
    }

    #[test]
    fn commands_return_output_and_errors() {
        let stop = AtomicBool::new(false);
        let mut host = SystemHost::default();
        assert_eq!(
            host.command("echo \"a b\" & echo c", &stop)
                .unwrap()
                .replace('\r', ""),
            "\"a b\" \nc\n"
        );
        let error = host
            .command("echo bad news 1>&2 & exit 3", &stop)
            .unwrap_err();
        assert_eq!(error, "The command failed (code 3). bad news");
        stop.store(true, Ordering::Release);
        let started = Instant::now();
        let _ = host.command("ping -n 20 127.0.0.1", &stop);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn windows_have_programs() {
        for window in list_windows() {
            assert!(!window.title.is_empty());
        }
    }
}
