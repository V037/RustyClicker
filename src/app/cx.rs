//! What every part of the interface shares: settings, background jobs, textures, messages,
//! and the commands that parts send to the app.

use crate::{
    expr::Value,
    flow::{Area, Flow, ImageAsset, Look, Place, Step, StepId},
    keys::Combo,
    run::{Host, Picture},
    runtime::Runtime,
    store::Settings,
    win::{Cloak, host::SystemHost, overlay, picker},
};
use eframe::egui::{self, ColorImage, Id, TextureHandle, TextureOptions};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

/// Something only the app as a whole can do.
#[derive(Debug)]
pub enum Cmd {
    OpenClicker,
    OpenSettings,
    OpenGallery,
    OpenFlow(String),
    AddFlow(Box<Flow>),
    DuplicateFlow(String),
    DeleteFlow(String),
    ImportFlow,
    ExportFlow(String),
    /// Choose a step to add there.
    AddStep(Place),
    ToggleRecording,
    /// Run just this step, with the values of the last run.
    TryStep(Box<Step>),
    RunFrom(StepId),
    RestartAsAdmin,
}

/// Something to look for right now, to see whether a step would work.
pub enum Probe {
    Image {
        look: Look,
        asset: ImageAsset,
    },
    Text {
        text: String,
        area: Area,
    },
    Color {
        rgb: [u8; 3],
        tolerance: u8,
        area: Area,
    },
    /// Read the text in an area.
    Read {
        area: Area,
    },
}

#[derive(Clone, Debug)]
pub struct ProbeResult {
    pub good: bool,
    pub text: String,
    /// A strictness that would have worked.
    pub suggest: Option<f32>,
}

enum Done {
    Picked(Option<picker::Picked>),
    Probed(ProbeResult),
}

pub struct Toast {
    pub text: String,
    pub until: Instant,
    pub bad: bool,
    /// A deleted flow that can be brought back.
    pub restore: Option<Box<Flow>>,
}

pub struct Cx {
    pub egui: egui::Context,
    pub runtime: Runtime,
    pub settings: Settings,
    pub commands: Vec<Cmd>,
    pub toasts: Vec<Toast>,
    /// Id and name of every flow.
    pub flows: Vec<(String, String)>,
    /// Variables of the open flow.
    pub vars: Vec<String>,
    /// Their values in the latest run.
    pub values: BTreeMap<String, Value>,
    /// Every global hotkey and what it is for.
    pub key_uses: Vec<(Combo, String)>,
    pub elevated: bool,
    /// The hotkey field that waits for a key, and the keys that were down already.
    pub capturing: Option<(Id, Vec<u16>)>,
    /// Put the cursor into the first text field.
    pub focus_first: bool,
    /// An image that was replaced and may be unused now.
    pub replaced_image: Option<String>,
    picked: Option<(Id, picker::Picked)>,
    probes: HashMap<Id, ProbeResult>,
    busy: Option<Id>,
    #[expect(clippy::type_complexity)]
    done: (mpsc::Sender<(Id, Done)>, mpsc::Receiver<(Id, Done)>),
    textures: HashMap<usize, (Arc<Vec<u8>>, Option<TextureHandle>)>,
}

impl Cx {
    pub fn new(egui: &egui::Context, runtime: Runtime, settings: Settings) -> Self {
        Self {
            egui: egui.clone(),
            runtime,
            settings,
            commands: Vec::new(),
            toasts: Vec::new(),
            flows: Vec::new(),
            vars: Vec::new(),
            values: BTreeMap::new(),
            key_uses: Vec::new(),
            elevated: crate::win::elevation::is_elevated(),
            capturing: None,
            focus_first: false,
            replaced_image: None,
            picked: None,
            probes: HashMap::new(),
            busy: None,
            done: mpsc::channel(),
            textures: HashMap::new(),
        }
    }

    pub fn cmd(&mut self, cmd: Cmd) {
        self.commands.push(cmd);
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.add_toast(text.into(), false, None);
    }
    pub fn toast_bad(&mut self, text: impl Into<String>) {
        self.add_toast(text.into(), true, None);
    }
    pub fn add_toast(&mut self, text: String, bad: bool, restore: Option<Box<Flow>>) {
        let seconds = if bad || restore.is_some() { 8 } else { 3 };
        self.egui.request_repaint();
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast {
            text,
            until: Instant::now() + Duration::from_secs(seconds),
            bad,
            restore,
        });
    }

    pub fn flow_name(&self, id: &str) -> Option<String> {
        self.flows
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, name)| name.clone())
    }

    // ------------------------------------------------------------ background jobs

    fn job(&mut self, id: Id, work: impl FnOnce() -> Done + Send + 'static) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(id);
        let (send, ctx) = (self.done.0.clone(), self.egui.clone());
        std::thread::spawn(move || {
            let _ = send.send((id, work()));
            ctx.request_repaint();
        });
    }

    /// Lets the user mark something on the screen. The result goes to whoever asks for `id`.
    pub fn pick(&mut self, id: Id, mode: picker::Mode) {
        self.job(id, move || {
            let cloak = Cloak::new();
            let picked = picker::pick(mode);
            drop(cloak);
            crate::win::show_main_window(true);
            Done::Picked(picked)
        });
    }

    pub fn take_picked(&mut self, id: Id) -> Option<picker::Picked> {
        if self.picked.as_ref().is_some_and(|(i, _)| *i == id) {
            return self.picked.take().map(|(_, p)| p);
        }
        None
    }

    pub fn probe(&mut self, id: Id, probe: Probe) {
        self.probes.remove(&id);
        self.job(id, move || {
            let result = run_probe(probe);
            Done::Probed(result.unwrap_or_else(|text| ProbeResult {
                good: false,
                text,
                suggest: None,
            }))
        });
    }

    pub fn probing(&self, id: Id) -> bool {
        self.busy == Some(id)
    }
    pub fn probe_result(&self, id: Id) -> Option<&ProbeResult> {
        self.probes.get(&id)
    }
    pub fn forget_probe(&mut self, id: Id) {
        self.probes.remove(&id);
    }

    /// Collects finished jobs; call once per frame.
    pub fn poll(&mut self) {
        while let Ok((id, done)) = self.done.1.try_recv() {
            self.busy = None;
            match done {
                Done::Picked(picked) => self.picked = picked.map(|p| (id, p)),
                Done::Probed(result) => {
                    self.probes.insert(id, result);
                }
            }
        }
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if let Some(next) = self.toasts.iter().map(|t| t.until).min() {
            self.egui.request_repaint_after(next - now);
        }
    }

    // ------------------------------------------------------------ pictures

    /// The texture of a stored image, or `None` if it is damaged.
    pub fn texture(&mut self, asset: &ImageAsset) -> Option<TextureHandle> {
        let key = Arc::as_ptr(&asset.png) as usize;
        // The entry holds the bytes, so the address cannot be reused by another image.
        let (_, texture) = self.textures.entry(key).or_insert_with(|| {
            let texture = image::load_from_memory(&asset.png).ok().map(|image| {
                let image = image.to_rgba8();
                let size = [image.width() as usize, image.height() as usize];
                let pixels = ColorImage::from_rgba_unmultiplied(size, &image);
                self.egui
                    .load_texture("step image", pixels, TextureOptions::LINEAR)
            });
            (asset.png.clone(), texture)
        });
        texture.clone()
    }

    /// Frees textures of images nothing holds anymore.
    pub fn sweep_textures(&mut self) {
        self.textures
            .retain(|_, (png, _)| Arc::strong_count(png) > 1);
    }
}

fn run_probe(probe: Probe) -> Result<ProbeResult, String> {
    let mut host = SystemHost::default();
    let cloak = Cloak::new();
    // With our own window in front, "the active window" makes no sense here.
    let wide = |area: Area| {
        if area == Area::Window {
            Area::Everywhere
        } else {
            area
        }
    };
    let ok = |text: String| ProbeResult {
        good: true,
        text,
        suggest: None,
    };
    let no = |text: &str| ProbeResult {
        good: false,
        text: text.to_owned(),
        suggest: None,
    };
    const GREEN: u32 = 0x57_C7_8B;
    const AMBER: u32 = 0xE3_B3_41;
    match probe {
        Probe::Image { look, asset } => {
            let picture = Picture::new(&asset.name, &asset.png)?;
            let stop = AtomicBool::new(false);
            let hits = host.find_image(&picture, 0.5, look.color, wide(look.area), true, &stop)?;
            drop(cloak);
            let good: Vec<_> = hits
                .iter()
                .filter(|h| h.score >= look.strict)
                .map(|h| h.rect)
                .collect();
            let percent = |score: f32| (score * 100.0).floor();
            Ok(match (hits.first(), good.len()) {
                (None, _) => no("It is not on the screen right now."),
                (Some(best), 0) => {
                    overlay::highlight(vec![best.rect], AMBER);
                    ProbeResult {
                        good: false,
                        text: format!(
                            "Only a {}% match. Is it the marked spot?",
                            percent(best.score)
                        ),
                        suggest: Some(((best.score - 0.04) * 100.0).floor() / 100.0),
                    }
                }
                (Some(best), n) => {
                    overlay::highlight(good, GREEN);
                    let more = if n > 1 {
                        format!(", in {n} places")
                    } else {
                        String::new()
                    };
                    ok(format!("Found: {}% match{more}.", percent(best.score)))
                }
            })
        }
        Probe::Text { text, area } => {
            let (_, words) = host.read_text(wide(area))?;
            drop(cloak);
            Ok(match crate::run::find_phrase(&words, &text) {
                Some(rect) => {
                    overlay::highlight(vec![rect], GREEN);
                    ok("Found.".to_owned())
                }
                None => no("This text is not on the screen right now."),
            })
        }
        Probe::Color {
            rgb,
            tolerance,
            area,
        } => {
            let found = host.find_color(rgb, tolerance, wide(area))?;
            drop(cloak);
            Ok(match found {
                Some((x, y)) => {
                    overlay::highlight(vec![crate::run::Rect::new(x - 12, y - 12, 25, 25)], GREEN);
                    ok(format!("Found at {x}, {y}."))
                }
                None => no("This color is not on the screen right now."),
            })
        }
        Probe::Read { area } => {
            let (text, _) = host.read_text(wide(area))?;
            Ok(if text.trim().is_empty() {
                no("There is no readable text.")
            } else {
                ok(text)
            })
        }
    }
}
