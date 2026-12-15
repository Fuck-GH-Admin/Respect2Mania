//! Native GUI development workbench. Original note extraction uses the bounded asset adapter.
mod export_preview;
mod demo_playback;
mod interlude_preview;
mod locale;
mod opening_preview;
mod original_stage;
mod skin_library;
mod onboarding;
mod preferences;
mod theme;
#[cfg(feature = "video")]
mod media_preview;

use eframe::egui::{self, Color32, ColorImage, FontId, Key, Rect, TextureHandle, Vec2, pos2, vec2};
use egui_file_dialog::{DialogState, FileDialog};
use export_preview::{ExportPreview, PreviewRequest, StagePreview, TrialHit};
use locale::{tr, tr_format};
use onboarding::{Anchors, Guide, Step};
use preferences::NoteSettings;
#[cfg(feature = "video")]
use respect2mania_unity_probe::stage_video::StageVideo;
use respect2mania::{
    catalog::{self, Catalog}, gear::LEGACY_SCALE, layout::column_widths, note_design::{self, Lane, NoteDesign, Shape, TrackDesign},
    original_notes::{prepare_original_notes, SourceLanes},
    osk::{custom_skin, original_note_skin, write_skin, write_skin_file}, practice::{self, PracticeState}, steam,
};
use respect2mania_unity_probe::{AssetStore,export_progress::ExportStage,selection::{Components,DecorationChoice},sounds::{self,SoundIndex,Category as SoundCategory}};
use std::{path::{Path, PathBuf}, sync::{mpsc,Arc}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

type LoadResult = Result<(PathBuf, PathBuf, Catalog), String>;
const FIND_SHORTCUT: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, Key::F);
const SAVE_SHORTCUT: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, Key::S);

fn library_sound(category: &str) -> Option<SoundCategory> {
    match category {
        "fever_sound" => Some(SoundCategory::Fever),
        "clear_sound" => Some(SoundCategory::Clear),
        _ => None,
    }
}
#[derive(Clone)]
struct OriginalNotes { name: String, source: SourceLanes }
type OriginalResult = Result<OriginalNotes,String>;

#[derive(Clone)]
enum NoteArtwork {
    Client,
    Custom,
    Original(OriginalNotes),
}

impl NoteArtwork {
    fn name(&self) -> Option<&str> {
        match self {
            Self::Client => None,
            Self::Custom => Some(catalog::CUSTOM_NOTE),
            Self::Original(note) => Some(&note.name),
        }
    }
}

struct NoteLoad {
    name: String,
    result: mpsc::Receiver<OriginalResult>,
}

enum ExportMessage {
    Stage(ExportStage),
    Finished(Result<(PathBuf, Vec<String>), String>),
}

struct ExportTask {
    messages: mpsc::Receiver<ExportMessage>,
    stage: ExportStage,
    started: Instant,
}

fn export_stage_label(stage: ExportStage) -> &'static str {
    use ExportStage::*;
    let chinese = match stage {
        Catalogue => "正在读取皮肤库",
        Notes => "正在准备音符",
        Gear => "正在读取 Gear 和饰件素材",
        Decorations => "正在渲染 DJMAX 饰件",
        Layout => "正在生成 Mania 舞台",
        Effects => "正在准备判定、击键特效和连击",
        Sounds => "正在准备音效",
        Archive => "正在写入 .osk",
        Practice => "正在写入对照谱",
    };
    tr(stage.english_label(), chinese)
}

fn original_from_fixture(path:&Path)->OriginalResult{
    let mut store=AssetStore::new();
    store.add_bundle(path)?;
    let cabs=store.bundle_cabs(path)?;
    let root=store.find_container(&cabs,"Assets/Fixture/Note.prefab")?;
    let source=store.extract_notes(root,&[4,5,6,8],true)?;
    Ok(OriginalNotes{name:"Synthetic fixture".into(),source})
}
struct LaneTextures {
    parts: [TextureHandle;4],
    art: Arc<Lane>,
    marker_frames: [usize; 4],
    held_body: Option<(TextureHandle, usize)>,
}

// Layout and lane textures are updated together when the new stage first has artwork.
struct PreviewLayout {
    keys: usize,
    upscroll: bool,
    client_notes: bool,
    track_colours: Vec<Option<[u8; 3]>>,
}

impl PreviewLayout {
    fn new(keys: usize, upscroll: bool, client_notes: bool, design: &NoteDesign) -> Self {
        let track_colours = design
            .for_mode(keys)
            .expect("validated preview keys")
            .into_iter()
            .map(|track| track.track_colour)
            .collect();
        Self { keys, upscroll, client_notes, track_colours }
    }
}

const PREVIEW_SETTLE_TIME: Duration = Duration::from_millis(90);

impl LaneTextures {
    fn update_markers(&mut self, frame: usize) -> bool {
        let mut playing = false;
        for part in [0, 1, 3] {
            let frames = &self.art.animations[part];
            if frames.len() < 2 { continue; }
            playing = true;
            let index = frame % frames.len();
            let previous = self.marker_frames[part];
            if !Arc::ptr_eq(&frames[previous], &frames[index]) {
                let image = &frames[index];
                let pixels = ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw());
                self.parts[part].set(pixels, egui::TextureOptions::LINEAR);
            }
            self.marker_frames[part] = index;
        }
        playing
    }

    fn update_held_body(&mut self, ctx: &egui::Context, milliseconds: f64) {
        let frames = &self.art.animations[2];
        if frames.len() < 2 { return; }
        // Legacy mania advances the hold-body image only while this note is held.
        let index = (milliseconds.max(0.0) / 30.0) as usize % frames.len();
        if let Some((_, previous)) = &self.held_body {
            if Arc::ptr_eq(&frames[*previous], &frames[index]) { return; }
        }
        let image = &frames[index];
        let pixels = ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw());
        match &mut self.held_body {
            Some((texture, displayed)) => {
                texture.set(pixels, egui::TextureOptions::LINEAR);
                *displayed = index;
            }
            None => self.held_body = Some((ctx.load_texture("hold-body-active", pixels, egui::TextureOptions::LINEAR), index)),
        }
    }

    fn body(&self, holding: bool) -> &TextureHandle {
        if holding {
            if let Some((texture, _)) = &self.held_body { return texture; }
        }
        &self.parts[2]
    }
}
#[derive(Clone, Copy)]
enum ExportKind {
    Skin,
    Practice,
}

#[derive(Clone, Copy)]
enum FileAction {
    LoadGame,
    Export(ExportKind),
}

fn sound_preset_name(name: &str) -> &str {
    if name == "default" { tr("default", "默认") } else { name }
}

fn sound_event_label(event: &str) -> &str {
    match event {
        "fever_start" => tr("fever_start", "Fever 启动"),
        "maxcombo" => tr("maxcombo", "全连"),
        "perfect" => tr("perfect", "全准"),
        _ => event,
    }
}

fn sound_audition_controls(ui: &mut egui::Ui, index: &SoundIndex, category: SoundCategory, name: &str) -> Option<String> {
    let events = index.events(category, name).ok()?;
    ui.horizontal_wrapped(|ui| {
        let mut selected = None;
        for event in events {
            let button = egui::Button::new(tr_format!("Play {}", "试听 {}", sound_event_label(event)));
            if ui.add_enabled(cfg!(feature = "audio"), button).clicked() {
                selected = Some(event.to_owned());
            }
        }
        selected
    }).inner
}

fn file_picker(title: &str, directory: PathBuf) -> FileDialog {
    FileDialog::new()
        .as_modal(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .title(title)
        .labels(locale::file_dialog_labels())
        .initial_directory(directory)
}

struct Workbench {
    game: String,
    catalog: Option<Catalog>,
    aa: Option<PathBuf>,
    notes: NoteArtwork,
    components: Components,
    unbind_decorations: bool,
    independent_coolbomb: bool,
    sound_index: Option<Arc<SoundIndex>>,
    sound_loading: Option<mpsc::Receiver<Result<SoundIndex,String>>>,
    fever_sound: Option<String>,
    clear_sound: Option<String>,
    #[cfg(feature="audio")]
    audition: Option<respect2mania_audio::Playback>,
    #[cfg(feature="audio")]
    audition_loading: Option<mpsc::Receiver<Result<respect2mania_audio::DecodedClip,String>>>,
    requested_note: Option<String>,
    original_loading: Option<NoteLoad>,
    export_loading: Option<ExportTask>,
    tpk: String,
    loading: Option<mpsc::Receiver<LoadResult>>,
    search: String,
    category: &'static str,
    skin_library: skin_library::SkinLibrary,
    guide: Guide,
    design: NoteDesign,
    note_settings: NoteSettings,
    note_settings_error: Option<String>,
    modes: [bool;10],
    keys: usize,
    upscroll: bool,
    skin_name_override: String,
    last_save_directory: Option<PathBuf>,
    file_dialog: Option<(FileAction, FileDialog)>,
    status: String,
    preview_key: Option<(usize, NoteDesign, bool)>,
    textures: Vec<LaneTextures>,
    shown_layout: PreviewLayout,
    note_clock: Instant,
    stage: Option<StagePreview>,
    pending_stage: Option<(PreviewRequest, Instant)>,
    previous_stage: Option<ExportPreview>,
    show_original_gear: bool,
    original_gear_mode: usize,
    original_gear_speed: f64,
    original_gear: Option<original_stage::OriginalStagePreview>,
    original_note_colours: respect2mania_unity_probe::prefab::NoteColours,
    original_preview_effects: respect2mania_unity_probe::prefab::PreviewEffects,
    original_demo_options: original_stage::DemoOptions,
    #[cfg(feature = "video")]
    media: Option<media_preview::MediaPreview>,
    speed: f64,
    practice: Option<(Instant, PracticeState)>,
    preview_hit: Option<TrialHit>,
    sound_enabled: bool,
    #[cfg(feature="audio")]
    audio: Option<respect2mania_audio::Playback>,
    smoke: Option<PathBuf>,
    smoke_original: bool,
    #[cfg(feature="audio-null-probe")]
    smoke_audio: Option<(Instant,respect2mania_audio::Playback)>,
    smoke_frames: usize,
}
impl Workbench {
    fn new(cc: &eframe::CreationContext<'_>, smoke: Option<PathBuf>, fixture: Option<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);
        locale::initialize(&cc.egui_ctx);
        cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Title(
            tr("Respect2Mania Rust dev", "Respect2Mania 皮肤工作台").into(),
        ));
        let smoke_original=fixture.is_some();
        let notes = fixture.map_or(NoteArtwork::Custom, |path| {
            NoteArtwork::Original(original_from_fixture(&path).unwrap_or_else(|error| {
                eprintln!("Original fixture failed: {error}");
                std::process::exit(1);
            }))
        });
        let mut components = Components::default();
        components.gear_variant.seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        let (note_settings, loaded_design) = NoteSettings::open(smoke.is_none());
        let (design, note_settings_error) = match loaded_design {
            Ok(design) => (design, None),
            Err(error) => (NoteDesign::default(), Some(tr_format!("Could not load the saved note palette ({error})", "无法加载已保存的音符配色（{error}）"))),
        };
        let shown_layout = PreviewLayout::new(4, false, false, &design);
        Self {
            game: String::new(), catalog: None, aa:None, notes, components, unbind_decorations: false, independent_coolbomb: false, sound_index:None,sound_loading:None,fever_sound:None,clear_sound:None,#[cfg(feature="audio")] audition:None,#[cfg(feature="audio")] audition_loading:None,requested_note:None,original_loading:None, export_loading:None,
            tpk:String::new(),loading: None, search: String::new(),
            category: "note", skin_library: Default::default(), guide: Guide::new(smoke.is_none()), design, note_settings, note_settings_error,
            modes: std::array::from_fn(|i| matches!(i+1,4|5|6|8)), keys: 4, upscroll: false,
            skin_name_override: String::new(), last_save_directory: None, file_dialog: None,
            status: tr("Load your local DJMAX installation to browse original skins.", "请定位本机的 DJMAX 安装目录以浏览原版皮肤。").into(),
            preview_key: None, textures: Vec::new(),
            shown_layout,
            note_clock: Instant::now(), speed: practice::DEFAULT_SPEED,
            stage: None, pending_stage: None, previous_stage: None,
            show_original_gear: false, original_gear_mode: 4, original_gear_speed: 6.0, original_gear: None,
            original_note_colours: Default::default(),
            original_preview_effects: Default::default(),
            original_demo_options: Default::default(),
            #[cfg(feature = "video")]
            media: None,
            practice: None, preview_hit: None, sound_enabled:cfg!(feature="audio"), #[cfg(feature="audio")] audio:None,
            smoke, smoke_original, #[cfg(feature="audio-null-probe")] smoke_audio:None, smoke_frames: 0,
        }
    }
    fn start_load(&mut self, path: Option<PathBuf>) {
        if self.loading.is_some() || self.original_loading.is_some() { return; }
        let (send, recv) = mpsc::channel();
        self.loading = Some(recv);
        self.status = tr("Reading local catalog…", "正在读取本机皮肤库…").into();
        std::thread::spawn(move || {
            let result = (|| {
                let install = match path {
                    Some(path) if path.as_os_str().is_empty() => {
                        return Err(tr("Enter a game or Steam directory.", "请输入游戏或 Steam 目录。").into());
                    }
                    Some(path) => steam::manual_installation(&path).map_err(|e| e.to_string())?,
                    None => steam::find_installation().ok_or(tr("Steam installation not found", "未找到 Steam 中的 DJMAX 安装"))?,
                };
                let catalog = catalog::load_catalog(&install.aa).map_err(|e|e.to_string())?;
                Ok((install.game_directory().to_owned(), install.aa.clone(), catalog))
            })();
            let _ = send.send(result);
        });
    }
    fn poll_load(&mut self, ctx: &egui::Context) {
        let Some(receiver) = &self.loading else { return };
        match receiver.try_recv() {
            Ok(Ok((path, aa, catalog))) => {
                self.game = path.to_string_lossy().into_owned();
                let pick = |category, name| {
                    let items = &catalog[category];
                    items.iter().find(|asset| asset.name == name)
                        .or_else(|| items.first())
                        .map(|asset| asset.name.clone())
                };
                let note = catalog["note"].iter().find(|asset| asset.name == catalog::DEFAULT_NOTE)
                    .map(|asset| asset.name.clone());
                self.components.gear = pick("gear", catalog::DEFAULT_GEAR);
                self.components.judgement = pick("judgement", catalog::DEFAULT_JUDGEMENT);
                self.components.coolbomb = pick("coolbomb", catalog::DEFAULT_COOLBOMB);
                self.components.combo = pick("combo", catalog::DEFAULT_COMBO);
                for choice in &mut self.components.decoration_choices {
                    if let DecorationChoice::Gear(name) = choice {
                        if !catalog["gear"].iter().any(|asset| &asset.name == name) {
                            *choice = DecorationChoice::Follow;
                        }
                    }
                }
                self.catalog = Some(catalog);
                self.skin_library = Default::default();
                self.retain_stage();
                self.original_gear = None;
                self.search.clear();
                self.aa = Some(aa);
                #[cfg(feature = "video")]
                { self.media = None; }
                self.sound_index = None;
                self.sound_loading = None;
                self.fever_sound = None;
                self.clear_sound = None;
                self.stop_audition();
                self.loading = None;
                self.set_notes(NoteArtwork::Custom);
                self.start_sound_scan();
                if let Some(note) = note {
                    self.select_note(note);
                } else {
                    self.status = tr("DJMAX skin library loaded.", "DJMAX 皮肤库已加载。").into();
                }
            }
            Ok(Err(error)) => {
                self.status = tr_format!("Could not load the game ({error})", "无法加载游戏目录（{error}）");
                self.loading = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => { self.status = tr("Catalog worker stopped.", "皮肤库读取中断。").into(); self.loading = None; }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
        }
    }
    fn start_sound_scan(&mut self){
        if self.sound_loading.is_some()||self.loading.is_some(){return;}
        self.stop_audition();
        let Some(aa)=self.aa.clone()else{self.status=tr("Load the local game catalog first.", "请先加载本机游戏目录。").into();return;};
        let tpk=self.tpk.trim().to_owned();
        let (send,recv)=mpsc::channel();self.sound_loading=Some(recv);
        std::thread::spawn(move||{
            let result=(||{
                let packs=sounds::packs_for(&aa)?;
                SoundIndex::scan_with_tpk(&packs,(!tpk.is_empty()).then(||Path::new(&tpk)))
            })();
            let _=send.send(result);
        });
    }
    fn poll_sound_scan(&mut self,ctx:&egui::Context){
        let Some(recv)=&self.sound_loading else{return};
        match recv.try_recv(){
            Ok(Ok(index))=>{
                let initial = self.sound_index.is_none();
                for (category, choice) in [(SoundCategory::Fever, &mut self.fever_sound), (SoundCategory::Clear, &mut self.clear_sound)] {
                    let names = index.names(category);
                    if initial {
                        *choice = names.first().map(|name| (*name).to_owned());
                    } else if choice.as_deref().is_some_and(|name| !names.contains(&name)) {
                        *choice = None;
                    }
                }
                self.sound_index = Some(Arc::new(index));
                self.sound_loading = None;
            }
            Ok(Err(error))=>{self.status=tr_format!("Sound scan failed ({error})", "扫描音效失败（{error}）");self.sound_loading=None;}
            Err(mpsc::TryRecvError::Disconnected)=>{self.status=tr("Sound scan stopped", "音效目录扫描中断").into();self.sound_loading=None;}
            Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(Duration::from_millis(100)),
        }
    }
    fn stop_audition(&mut self){
        #[cfg(feature="audio")]
        {self.audition=None;self.audition_loading=None;}
    }
    fn start_audition(&mut self,category:SoundCategory,name:String,event:String){
        #[cfg(feature="audio")]
        {
            let Some(index)=self.sound_index.clone()else{return};
            self.stop_practice();self.stop_audition();
            #[cfg(feature = "video")]
            if let Some(media) = &mut self.media { media.pause(); }
            let(send,recv)=mpsc::channel();self.audition_loading=Some(recv);
            self.status=tr_format!("Decoding {name} · {event}…", "正在解码 {name} · {event}…");
            std::thread::spawn(move||{
                let result=index.read(category,&name,&event).and_then(|ogg|respect2mania_audio::decode_vorbis(&ogg));
                let _=send.send(result);
            });
        }
        #[cfg(not(feature="audio"))]
        {let _=(category,name,event);self.status=tr("This build has no audio backend.", "此构建不含音频功能。").into();}
    }
    fn poll_audition(&mut self,ctx:&egui::Context){
        #[cfg(feature="audio")]
        {
            if let Some(recv)=&self.audition_loading{
                match recv.try_recv(){
                    Ok(Ok(clip))=>{
                        self.audition_loading=None;
                        let info=format!("{} Hz, {} channel(s), {:.2}s",clip.sample_rate(),clip.channels(),clip.duration_ms()/1000.0);
                        match respect2mania_audio::Playback::clip(clip){
                            Ok(playback)=>{self.audition=Some(playback);self.status=tr_format!("Playing original sound · {info}", "正在试听原音效 · {info}");}
                            Err(error)=>self.status=tr_format!("Audio output failed ({error})", "播放音频失败（{error}）"),
                        }
                    }
                    Ok(Err(error))=>{self.audition_loading=None;self.status=tr_format!("Sound audition failed ({error})", "试听失败（{error}）");}
                    Err(mpsc::TryRecvError::Disconnected)=>{self.audition_loading=None;self.status=tr("Sound decoder stopped", "音效解码中断").into();}
                    Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(Duration::from_millis(40)),
                }
            }
            if let Some(playback)=&mut self.audition{
                let result=playback.time_ms();
                match result{
                    Ok(time) if playback.duration_ms().is_some_and(|end|time>=end)=>{
                        self.audition=None;self.status=tr("Sound preview finished.", "音效试听结束。").into();
                    }
                    Ok(_)=>ctx.request_repaint_after(Duration::from_millis(40)),
                    Err(error)=>{self.audition=None;self.status=tr_format!("Audio output failed ({error})", "播放音频失败（{error}）");}
                }
            }
        }
        #[cfg(not(feature="audio"))]
        let _=ctx;
    }
    fn stop_practice(&mut self){
        self.practice=None;
        self.preview_hit=None;
        #[cfg(feature="audio")]
        {self.audio=None;}
    }
    fn start_practice(&mut self){
        self.stop_audition();self.stop_practice();
        let chart=match practice::practice_chart(self.keys){Ok(chart)=>chart,Err(error)=>{self.status=error.to_string();return;}};
        if self.sound_enabled{
            #[cfg(feature="audio")]
            match respect2mania_audio::Playback::practice(&chart){
                Ok(audio)=>self.audio=Some(audio),
                Err(error)=>{self.status=tr_format!("Practice started in silence because audio could not start ({error}).", "音频设备无法启动，已进入静音试玩（{error}）。");}
            }
            #[cfg(not(feature="audio"))]
            {self.status=tr("This build has no audio backend; use silent practice.", "此构建不含音频功能，可静音试玩。").into();return;}
        }
        self.practice=Some((Instant::now(),PracticeState::new(chart)));
    }
    fn set_notes(&mut self, notes: NoteArtwork) {
        self.requested_note = None;
        self.notes = notes;
        self.preview_key = None;
        self.stop_practice();
    }

    fn select_note(&mut self, name: String) {
        if self.notes.name() == Some(&name) {
            self.requested_note = None;
            self.status = tr_format!("Using {name} notes", "正在使用音符 {name}");
            return;
        }
        self.status = tr_format!("Loading original note {name}…", "正在加载原版音符 {name}…");
        self.requested_note = Some(name);
        self.stop_practice();
        self.start_requested_note();
    }

    fn start_requested_note(&mut self) {
        if self.original_loading.is_some() {
            return;
        }
        let Some(name) = self.requested_note.as_deref() else { return };
        let asset = self.catalog.as_ref().zip(self.aa.as_ref()).and_then(|(catalog, aa)| {
            let asset = catalog["note"].iter().find(|asset| asset.name == name)?;
            Some((asset.clone(), aa.clone()))
        });
        let Some((asset, aa)) = asset else {
            self.status = tr_format!("Note {name} could not be found in the local library.", "在本机皮肤库中找不到音符 {name}。");
            self.requested_note = None;
            return;
        };
        let tpk = self.tpk.trim().to_owned();
        let (send, result) = mpsc::channel();
        self.original_loading = Some(NoteLoad { name: asset.name.clone(), result });
        std::thread::spawn(move || {
            let result = (|| {
                let mut store = AssetStore::new();
                if !tpk.is_empty() { store.load_tpk(Path::new(&tpk))?; }
                let root = store.load_prefab(&aa, &asset)?;
                let source = match store.extract_notes(root, &[4, 5, 6, 8], true) {
                    Ok(source) => source,
                    Err(error) => {
                        eprintln!("{}: 8B L/R artwork could not be loaded: {error}", asset.name);
                        store.extract_notes(root, &[4, 5, 6], false)?
                    }
                };
                Ok(OriginalNotes { name: asset.name, source })
            })();
            let _ = send.send(result);
        });
    }

    fn poll_original(&mut self, ctx: &egui::Context) {
        let Some(load) = &self.original_loading else { return };
        let result = match load.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => Err("the note worker stopped".into()),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(40));
                return;
            }
        };
        let load = self.original_loading.take().expect("completed note load");
        if self.requested_note.as_deref() == Some(&load.name) {
            self.requested_note = None;
            match result {
                Ok(note) => {
                    self.status = tr_format!("Loaded original note {}", "已加载原版音符 {}", note.name);
                    self.set_notes(NoteArtwork::Original(note));
                }
                Err(error) => self.status = tr_format!("Could not load {} ({error})", "无法加载 {}（{error}）", load.name),
            }
        }
        self.start_requested_note();
    }
    fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(task) = &mut self.export_loading else { return; };
        loop {
            let result = match task.messages.try_recv() {
                Ok(ExportMessage::Stage(stage)) => {
                    task.stage = stage;
                    continue;
                }
                Ok(ExportMessage::Finished(result)) => result,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.export_loading = None;
                    self.status = tr("Export worker stopped.", "导出任务中断。").into();
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                    return;
                }
            };
            self.export_loading = None;
            self.status = match result {
                Ok((path, warnings)) => {
                    let saved = tr_format!("Saved {}", "已保存 {}", path.display());
                    if warnings.is_empty() { saved } else { format!("{saved} | {}", warnings.join("; ")) }
                }
                Err(error) => tr_format!("Export failed ({error})", "导出失败（{error}）"),
            };
            return;
        }
    }
    fn refresh_textures(&mut self, ctx: &egui::Context) {
        let lr = self.keys == 8 && matches!(self.notes, NoteArtwork::Original(_)) && self.use_8k_lr();
        if self.preview_key.as_ref().is_some_and(|(mode, design, mapped)| {
            *mode == self.keys && design == &self.design && *mapped == lr
        }) { return; }
        if matches!(self.notes, NoteArtwork::Client) {
            self.textures.clear();
            self.preview_key = Some((self.keys, self.design.clone(), false));
            return;
        }
        let tracks = self.design.for_mode(self.keys).expect("validated UI state");
        let original_lanes=match &self.notes{
            NoteArtwork::Original(original)=>match prepare_original_notes(&original.source,&[self.keys],&self.design,lr){
                Ok(mut lanes)=>lanes.remove(&self.keys),
                Err(error)=>{self.status=tr_format!("Preview failed ({error})", "预览失败（{error}）");self.textures.clear();self.stop_practice();self.preview_key=Some((self.keys,self.design.clone(),lr));return;}
            },
            _=>None,
        };
        let mut result = Vec::new();
        for (index, track) in tracks.into_iter().enumerate() {
            let shape = track.shape.unwrap_or(self.design.shape);
            let colour = track.note_colour.unwrap_or_else(||self.design.colour(shape));
            let lane = if let Some(lanes)=&original_lanes{lanes[index].clone()}
            else{match note_design::custom_note_parts(shape,colour,self.design.scale) {
                Ok(lane) => Arc::new(lane), Err(e) => { self.status = e.to_string(); self.textures.clear();self.stop_practice();return; }
            }};
            let parts = std::array::from_fn(|i| {
                let img = lane.animations[i].first().unwrap_or(&lane.parts[i]);
                let data = ColorImage::from_rgba_unmultiplied([img.width() as usize,img.height() as usize],img.as_raw());
                ctx.load_texture(format!("lane-{index}-{i}"),data,egui::TextureOptions::LINEAR)
            });
            result.push(LaneTextures {
                parts, art: lane, marker_frames: [0; 4], held_body: None,
            });
        }
        self.textures = result;
        self.note_clock = Instant::now();
        self.preview_key = Some((self.keys, self.design.clone(), lr));
    }

    fn animate_notes(&mut self, ctx: &egui::Context) {
        if !matches!(self.notes, NoteArtwork::Original(_)) || ctx.input(|input| input.viewport().minimized == Some(true)) { return; }
        let practice = self.practice.as_ref().map(|(_, state)| state);
        let milliseconds = practice.map_or_else(|| self.note_clock.elapsed().as_secs_f64() * 1000.0, |state| state.time);
        let frame = (milliseconds * 60.0 / 1000.0) as usize;
        let mut playing = false;
        for textures in &mut self.textures {
            playing |= textures.update_markers(frame);
        }
        if let Some(practice) = practice {
            for note in &practice.notes {
                if let Some(started) = note.holding_since {
                    if let Some(textures) = self.textures.get_mut(note.note.lane) {
                        textures.update_held_body(ctx, practice.time - started);
                    }
                }
            }
        }
        if playing && practice.is_none() { ctx.request_repaint_after(Duration::from_millis(16)); }
    }

    fn decoration_choices(&self) -> [DecorationChoice; 3] {
        if !self.components.decorations {
            std::array::from_fn(|_| DecorationChoice::Off)
        } else if self.unbind_decorations {
            self.components.decoration_choices.clone()
        } else {
            std::array::from_fn(|_| DecorationChoice::Follow)
        }
    }

    fn selected_coolbomb(&self, note: Option<&str>) -> Option<&str> {
        if self.independent_coolbomb {
            self.components.coolbomb.as_deref()
        } else {
            catalog::matching_coolbomb(self.catalog.as_ref()?, note?)
        }
    }

    fn supports_8k_lr(&self) -> bool {
        match &self.notes {
            NoteArtwork::Original(note) => note.source.contains_key(&8),
            _ => true,
        }
    }

    fn use_8k_lr(&self) -> bool {
        self.components.djmax_8k_lr && self.supports_8k_lr()
    }

    fn export_components(&self) -> Components {
        let mut components = self.components.clone();
        components.coolbomb = if components.hit_explosions { self.selected_coolbomb(self.notes.name()).map(str::to_owned) } else { None };
        components.djmax_8k_lr = self.use_8k_lr();
        components.decoration_choices = self.decoration_choices();
        components
    }

    fn retain_stage(&mut self) {
        self.pending_stage = None;
        if let Some(scene) = self.stage.take().and_then(StagePreview::into_scene) {
            self.previous_stage = Some(scene);
        }
    }

    fn suspend_osk_preview(&mut self) {
        if self.stage.as_mut().is_some_and(StagePreview::suspend) {
            self.pending_stage = None;
        } else {
            self.retain_stage();
            if self.previous_stage.as_ref().is_some_and(|scene| !scene.fits_hidden_budget(0)) {
                self.previous_stage = None;
            }
        }
    }

    fn update_osk_preview(&mut self, ctx: &egui::Context) {
        if self.requested_note.is_some() {
            if self.pending_stage.is_some() || self.stage.as_ref().is_some_and(|stage| stage.scene().is_none()) {
                self.retain_stage();
            }
            return;
        }
        let desired = self.aa.as_ref().and_then(|path| {
            let mut components = self.export_components();
            components.djmax_8k_lr &= self.keys == 8;
            components.needs_assets().then(|| PreviewRequest {
                aa: path.clone(), schema: self.tpk.trim().to_owned(), components,
                keys: self.keys, upscroll: self.upscroll,
            })
        });
        let current = self.pending_stage.as_ref().map(|(request, _)| request)
            .or_else(|| self.stage.as_ref().map(|stage| &stage.request));
        if current != desired.as_ref() {
            self.stop_practice();
            self.retain_stage();
            self.pending_stage = desired.map(|request| (request, Instant::now() + PREVIEW_SETTLE_TIME));
        }
        if let Some((_, deadline)) = &self.pending_stage {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if !remaining.is_zero() {
                ctx.request_repaint_after(remaining);
                return;
            }
            let (request, _) = self.pending_stage.take().expect("scheduled preview");
            let catalog = self.catalog.as_ref().expect("preview request requires a loaded catalog");
            self.stage = Some(StagePreview::start(request, catalog.clone(), ctx.clone()));
        }
        let recovered = if let Some(stage) = &mut self.stage {
            let had_scene = stage.scene().is_some();
            let time = self.practice.as_ref().map(|(_, state)| state.time);
            let became_visible = match stage.update(ctx, time) {
                Ok(()) => !had_scene,
                Err(error) => {
                    self.status = format!("{} ({error})", tr("Stage preview failed", "舞台预览失败"));
                    false
                }
            };
            if stage.scene().is_none() { return; }
            became_visible
        } else {
            true
        };
        if recovered && self.status.starts_with(tr("Stage preview failed", "舞台预览失败")) {
            self.status = tr("OSK preview ready.", "OSK 预览已就绪。").into();
        }
        let client_notes = matches!(self.notes, NoteArtwork::Client);
        if self.shown_layout.upscroll != self.upscroll
            || self.shown_layout.client_notes != client_notes
            || self.preview_key.as_ref().is_none_or(|(mode, design, _)| {
                *mode != self.keys || *design != self.design
            })
        {
            self.shown_layout = PreviewLayout::new(self.keys, self.upscroll, client_notes, &self.design);
        }
        self.refresh_textures(ctx);
        self.previous_stage = None;
    }
    fn current_asset(&self) -> Option<&str> {
        match self.category {
            "note" => self.requested_note.as_deref().or_else(|| self.notes.name()),
            "gear" => self.components.gear.as_deref(),
            "judgement" => self.components.judgement.as_deref(),
            "combo" => self.components.combo.as_deref(),
            "coolbomb" => self.components.coolbomb.as_deref(),
            "fever_sound" => self.fever_sound.as_deref(),
            "clear_sound" => self.clear_sound.as_deref(),
            _ => None,
        }
    }

    fn select_component(&mut self, name: Option<String>) {
        match self.category{
            "note" => match name {
                None => {
                    self.set_notes(NoteArtwork::Client);
                    self.status = tr("Using osu!mania's note artwork.", "正在使用 osu!mania 默认音符。").into();
                }
                Some(name) if name == catalog::CUSTOM_NOTE => {
                    self.set_notes(NoteArtwork::Custom);
                    self.show_original_gear = false;
                    self.status = tr("Using custom notes.", "正在使用自定义音符。").into();
                }
                Some(name) => self.select_note(name),
            },
            "gear" => self.components.gear = name,
            "judgement" => self.components.judgement = name,
            "coolbomb" if self.independent_coolbomb => self.components.coolbomb = name,
            "combo" => self.components.combo = name,
            "fever_sound" | "clear_sound" => {
                self.stop_audition();
                if self.category == "fever_sound" { self.fever_sound = name; }
                else { self.clear_sound = name; }
                return;
            }
            _=>return,
        }
    }

    fn cycle_component(&mut self, forward: bool) {
        let mut names = vec![None];
        if let Some(category) = library_sound(self.category) {
            let Some(sounds) = &self.sound_index else { return };
            names.extend(sounds.names(category).into_iter().map(Some));
        } else {
            let Some(catalog) = &self.catalog else { return };
            if self.category == "note" { names.push(Some(catalog::CUSTOM_NOTE)); }
            names.extend(catalog[self.category].iter().map(|asset| Some(asset.name.as_str())));
        }
        let current = names.iter().position(|&name| name == self.current_asset()).unwrap_or(0);
        let step = if forward { 1 } else { names.len() - 1 };
        let name = names[(current + step) % names.len()].map(str::to_owned);
        self.search.clear();
        self.select_component(name);
    }

    fn library_tabs(&mut self, ui: &mut egui::Ui) {
        let categories = [
            ("note", tr("Notes", "音符")), ("gear", "Gear"), ("judgement", tr("Judgement", "判定")),
            ("combo", tr("Combo", "连击")), ("coolbomb", "Coolbomb"),
            ("fever_sound", tr("Fever sounds", "Fever 音效")),
            ("clear_sound", tr("Clear sounds", "通关音效")),
        ];
        let mut tabs = Vec::with_capacity(categories.len());
        let mut shift = None;
        let mut cycle = None;
        ui.horizontal_wrapped(|ui| {
            for (category, label) in categories {
                if category == "coolbomb" && !self.independent_coolbomb { continue; }
                let response = ui.selectable_label(self.category == category, label);
                if response.clicked() {
                    response.request_focus();
                    ui.ctx().request_repaint();
                    if self.category != category {
                        self.category = category;
                        self.search.clear();
                    }
                }
                if ui.is_enabled() && response.has_focus() {
                    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter {
                        horizontal_arrows: true, vertical_arrows: true, ..Default::default()
                    }));
                    let action = ui.input_mut(|input| {
                        [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight]
                            .into_iter().find(|&key| input.consume_key(egui::Modifiers::NONE, key))
                    });
                    match action {
                        Some(Key::ArrowUp) => shift = Some((tabs.len(), -1)),
                        Some(Key::ArrowDown) => shift = Some((tabs.len(), 1)),
                        Some(Key::ArrowLeft) => cycle = Some((category, false)),
                        Some(Key::ArrowRight) => cycle = Some((category, true)),
                        _ => {}
                    }
                }
                tabs.push((category, response));
            }
        });
        if let Some((index, delta)) = shift {
            let index = (index as isize + delta).rem_euclid(tabs.len() as isize) as usize;
            self.category = tabs[index].0;
            self.search.clear();
            tabs[index].1.request_focus();
        } else if let Some((category, forward)) = cycle.filter(|_| self.loading.is_none()) {
            self.category = category;
            self.cycle_component(forward);
        }
    }

    fn sound_library(&mut self, ui: &mut egui::Ui, category: SoundCategory) {
        let Some(index) = self.sound_index.clone() else {
            ui.small(tr("Scan the local sound packs to browse presets.", "扫描本机音效后即可浏览预设。"));
            return;
        };
        if ui.selectable_label(self.current_asset().is_none(), tr("No included sound", "无音效")).clicked() {
            self.select_component(None);
        }
        if let Some(name) = self.current_asset().map(str::to_owned) {
            if let Some(event) = sound_audition_controls(ui, &index, category, &name) {
                self.start_audition(category, name, event);
            }
        }
        let names = index.names(category);
        let search = skin_library::Search::new(&self.search, self.category);
        let mut chosen = None;
        egui::ScrollArea::vertical().id_salt("sound presets").show(ui, |ui| {
            for name in names {
                let label = sound_preset_name(name);
                if search.matches_name(label, name)
                    && ui.selectable_label(self.current_asset() == Some(name), label).clicked()
                {
                    chosen = Some(name.to_owned());
                }
            }
        });
        if chosen.is_some() {
            self.select_component(chosen);
        }
    }

    fn default_skin_name(&self) -> String {
        respect2mania::layout::automatic_skin_name(
            self.components.gear.as_deref(),
            self.notes.name(),
            self.components.judgement.as_deref(),
            self.components.combo.as_deref(),
        )
    }
    fn export_skin_name(&self) -> String {
        let name = self.skin_name_override.trim();
        if name.is_empty() { self.default_skin_name() } else { name.to_owned() }
    }
    fn choose_game_directory(&mut self) {
        let entered = Path::new(self.game.trim());
        let directory = if entered.is_dir() {
            entered.to_path_buf()
        } else {
            directories::BaseDirs::new()
                .map(|dirs| dirs.home_dir().to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."))
        };
        let mut dialog = file_picker(tr("Choose DJMAX, aa or Steam directory", "选择 DJMAX、aa 或 Steam 目录"), directory);
        dialog.pick_directory();
        self.stop_practice();
        self.file_dialog = Some((FileAction::LoadGame, dialog));
    }

    fn choose_export_file(&mut self, kind: ExportKind) {
        let (title, label, extension, filename) = match kind {
            ExportKind::Skin => (
                tr("Export osu!mania skin", "导出 osu!mania 皮肤"),
                tr("osu! skin", "osu! 皮肤"),
                "osk",
                respect2mania::layout::skin_filename(&self.export_skin_name()),
            ),
            ExportKind::Practice => (
                tr("Save osu!mania comparison chart", "保存 osu!mania 对照谱"),
                tr("osu! beatmap", "osu! 谱面"),
                "osz",
                format!("{} [{}K].osz", practice::TITLE, self.keys),
            ),
        };
        let directory = self.last_save_directory.clone().filter(|path| path.is_dir())
            .or_else(|| directories::UserDirs::new().map(|dirs| {
                dirs.download_dir()
                    .filter(|path| path.is_dir())
                    .unwrap_or_else(|| dirs.home_dir())
                    .to_path_buf()
            }))
            .unwrap_or_else(|| PathBuf::from("."));
        let mut dialog = file_picker(title, directory)
            .default_file_name(&filename)
            .add_save_extension(label, extension)
            .default_save_extension(label)
            .allow_file_overwrite(false);
        dialog.save_file();
        self.stop_practice();
        self.file_dialog = Some((FileAction::Export(kind), dialog));
    }

    fn poll_file_dialog(&mut self, ctx: &egui::Context) {
        let Some((action, dialog)) = &mut self.file_dialog else { return };
        if dialog.update(ctx).state() == DialogState::Open {
            return;
        }
        let action = *action;
        let picked = dialog.take_picked();
        self.file_dialog = None;
        let Some(path) = picked else { return };
        match action {
            FileAction::LoadGame => self.start_load(Some(path)),
            FileAction::Export(kind) => {
                self.last_save_directory = path.parent().map(Path::to_path_buf);
                self.export(path, kind);
            }
        }
    }

    fn export(&mut self, path: PathBuf, kind: ExportKind) {
        if self.export_loading.is_some() || self.loading.is_some() ||
            (matches!(kind, ExportKind::Skin) && (self.requested_note.is_some() || self.sound_loading.is_some()))
        {
            return;
        }
        let modes:Vec<_>=self.modes.iter().enumerate().filter_map(|(i,on)|on.then_some(i+1)).collect();
        let notes=self.notes.clone();let design=self.design.clone();
        let components = self.export_components();
        let aa=self.aa.clone();
        let catalog=self.catalog.clone();let tpk=self.tpk.trim().to_owned();
        let sound_index=self.sound_index.clone();let fever_sound=self.fever_sound.clone();let clear_sound=self.clear_sound.clone();
        let (keys,upscroll,name)=(self.keys,self.upscroll,self.export_skin_name());
        let (send, messages) = mpsc::channel();
        let initial_stage = match kind {
            ExportKind::Skin => ExportStage::Notes,
            ExportKind::Practice => ExportStage::Practice,
        };
        self.export_loading = Some(ExportTask { messages, stage: initial_stage, started: Instant::now() });
        self.status.clear();
        std::thread::spawn(move || {
            let progress = |stage| {
                let _ = send.send(ExportMessage::Stage(stage));
            };
            let result=(||->Result<(PathBuf,Vec<String>),String>{
                if matches!(kind, ExportKind::Practice) {
                    return practice::write_practice_chart(&practice::practice_chart(keys).map_err(|e|e.to_string())?,&path).map(|path|(path,vec![])).map_err(|e|e.to_string());
                }
                let mut skin = match notes {
                    NoteArtwork::Original(original) => original_note_skin(&original.source, &modes, &design, upscroll, components.djmax_8k_lr),
                    NoteArtwork::Custom => custom_skin(&modes, &design, upscroll),
                    NoteArtwork::Client => respect2mania::osk::default_note_skin(&modes, &design, upscroll),
                }.map_err(|e|e.to_string())?;
                let mut warnings=Vec::new();
                if components.needs_assets(){
                    let aa=aa.as_deref().ok_or("Load the game catalog before exporting components")?;
                    let catalog=catalog.as_ref().ok_or("Game catalog missing")?;
                    let mut store=AssetStore::new();
                    if !tpk.is_empty(){store.load_tpk(Path::new(&tpk))?;}
                    warnings=components.apply_with_progress(&mut store,aa,catalog,&mut skin,progress)?;
                    for warning in &warnings{eprintln!("{warning}");}
                }else{
                    if !components.hit_explosions{respect2mania::skin_effects::disable_hit_explosions(&mut skin);}
                    if !components.stage_lights{respect2mania::gear::disable_stage_lights(&mut skin);}
                }
                if fever_sound.is_some()||clear_sound.is_some(){
                    progress(ExportStage::Sounds);
                    let index=sound_index.as_ref().ok_or("Scan local sound packs before export")?;
                    index.add_to_skin(&mut skin,fever_sound.as_deref(),clear_sound.as_deref())?;
                }
                progress(ExportStage::Archive);
                let path = write_skin_file(&skin, &path, &name, "Respect2Mania").map_err(|e| e.to_string())?;
                if skin.may_require_stable_restart() {
                    warnings.insert(0, tr(
                        respect2mania::osk::STABLE_IMPORT_RESTART_WARNING,
                        "这个皮肤包包含大量贴图。若 osu!stable 导入后退出，请重开 osu! 并选择已安装的皮肤。",
                    ).into());
                }
                Ok((path, warnings))
            })();
            let _ = send.send(ExportMessage::Finished(result));
        });
    }
    fn left(&mut self, ui: &mut egui::Ui, step: Option<Step>) -> (Rect, Rect) {
        ui.heading(tr("Local skin library", "本机皮肤库"));
        let locate = ui.add_enabled_ui(onboarding::allows(step, Step::Locate), |ui| {
            ui.label(tr("DJMAX / aa / Steam directory", "DJMAX、aa 或 Steam 目录"));
            ui.text_edit_singleline(&mut self.game);
            ui.horizontal_wrapped(|ui| {
                let ready = self.loading.is_none() && self.original_loading.is_none();
                if ui.add_enabled(ready, egui::Button::new(tr("Auto detect", "自动定位"))).clicked() {
                    self.start_load(None);
                }
                if ui.add_enabled(ready, egui::Button::new(tr("Choose folder…", "选择目录…"))).clicked() {
                    self.choose_game_directory();
                }
                if ui.add_enabled(ready, egui::Button::new(tr("Load path", "加载路径"))).clicked() {
                    self.start_load(Some(PathBuf::from(self.game.trim())));
                }
            });
            if self.loading.is_some() {
                ui.spinner();
            }
        }).response.rect;
        ui.separator();
        ui.add_enabled_ui(step.is_none(), |ui| {
            egui::CollapsingHeader::new(tr("Advanced library options", "高级资源选项")).show(ui, |ui| {
                ui.label(tr("Optional local TPK path", "本机 TPK 路径（可选）"));
                ui.text_edit_singleline(&mut self.tpk);
            });
        });
        let library = ui.add_enabled_ui(onboarding::allows(step, Step::Library), |ui| {
            self.library_tabs(ui);
            let sounds = library_sound(self.category);
            let search_hint = if self.category == "note" {
                tr("Search by name, ball, or brick", "搜索名称、球或砖")
            } else if sounds.is_some() {
                tr("Search sounds", "搜索音效")
            } else {
                tr("Search skins", "搜索皮肤名称")
            };
            let search = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(search_hint));
            if step.is_none() && self.file_dialog.is_none()
                && ui.input_mut(|input| input.consume_shortcut(&FIND_SHORTCUT))
            {
                search.request_focus();
            }
            let ready = self.loading.is_none();
            ui.add_enabled_ui(ready, |ui| {
                let picked = self.current_asset().map(str::to_owned);
                let empty = if sounds.is_some() { tr("No included sound", "无音效") } else { tr("osu! default", "osu! 默认") };
                let summary = picked.as_deref().map_or(empty, |name| {
                    if name == catalog::CUSTOM_NOTE { tr("Custom notes", "自定义音符") }
                    else if sounds.is_some() { sound_preset_name(name) }
                    else { respect2mania::layout::component_name(self.category, name) }
                });
                let can_cycle = if sounds.is_some() { self.sound_index.is_some() } else { self.catalog.is_some() };
                if can_cycle {
                    ui.horizontal(|ui| {
                        let previous = ui.button("‹").on_hover_text(tr("Previous component", "上一款")).clicked();
                        let width = (ui.available_width() - 27.0).max(0.0);
                        let pending = self.category == "note" && self.requested_note.is_some();
                        let title = if pending { tr_format!("Loading {summary}…", "正在加载 {summary}…").into() } else { std::borrow::Cow::Borrowed(summary) };
                        ui.add_sized(vec2(width, 18.0), egui::Label::new(title.as_ref()).truncate());
                        let next = ui.button("›").on_hover_text(tr("Next component", "下一款")).clicked();
                        if previous || next { self.cycle_component(next); }
                    });
                }
                if let Some(category) = sounds {
                    self.sound_library(ui, category);
                    return;
                }
                if self.category == "note" && ui.selectable_label(
                    matches!(self.notes, NoteArtwork::Custom) && self.requested_note.is_none(),
                    tr("Custom notes", "自定义音符"),
                ).clicked() {
                    self.select_component(Some(catalog::CUSTOM_NOTE.into()));
                }
                if self.catalog.is_some() && ui.selectable_label(self.current_asset().is_none(), tr("osu! default", "osu! 默认")).clicked() {
                    self.select_component(None);
                }
                if let Some((catalog, aa)) = self.catalog.as_ref().zip(self.aa.as_deref()) {
                    let selected = self.current_asset().map(str::to_owned);
                    if let Some(name) = self.skin_library.show(
                        ui, aa, &self.tpk, &catalog[self.category], selected.as_deref(), &self.search, self.category,
                    ) {
                        self.select_component(Some(name));
                    }
                } else {
                    ui.small(tr("Load your local game to browse its catalog.", "加载本机游戏后即可浏览皮肤。"));
                }
            });
        }).response.rect.intersect(ui.clip_rect());
        (locate, library)
    }
    fn right(&mut self,ui:&mut egui::Ui) {
        let previous_design = self.design.clone();
        let can_change_note_art = !matches!(self.notes, NoteArtwork::Client);
        ui.heading(tr("Note export", "音符设置"));
        if let Some(error) = &self.note_settings_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_enabled_ui(matches!(self.notes, NoteArtwork::Custom),|ui|{
        ui.horizontal(|ui|{
            ui.selectable_value(&mut self.design.shape,Shape::Ball,tr("Ball", "球"));
            ui.selectable_value(&mut self.design.shape,Shape::Brick,tr("Brick", "砖"));
        });
        ui.horizontal(|ui|{ui.label(tr("Ball", "球"));ui.color_edit_button_srgb(&mut self.design.ball_colour);});
        ui.horizontal(|ui|{ui.label(tr("Brick", "砖"));ui.color_edit_button_srgb(&mut self.design.brick_colour);});
        });
        ui.add_enabled(can_change_note_art, egui::Slider::new(&mut self.design.scale,50..=100).text(tr("Size %", "音符大小 %")));
        ui.checkbox(&mut self.upscroll,tr("Upscroll", "上滚"));
        ui.separator();
        ui.label(tr("Preview / practice keys", "预览／试玩键数"));
        let old=self.keys;
        ui.add(egui::Slider::new(&mut self.keys,1..=10));
        if old!=self.keys{self.stop_practice();}
        let supports_lr = self.supports_8k_lr();
        let mut lr = self.use_8k_lr();
        if ui.add_enabled(supports_lr, egui::Checkbox::new(&mut lr, tr("Use DJMAX L/R artwork in 8K", "8K 使用 DJMAX L／R 素材")))
            .on_hover_text(tr("Use L/R textures in the two outer lanes. All eight osu!mania lanes have equal widths.", "最外侧两列使用 L／R 贴图，八条轨道保持等宽。"))
            .on_disabled_hover_text(tr("The selected note has no loadable 8B L/R artwork.", "所选音符缺少可用的 8B L／R 素材。")).changed()
        {
            self.components.djmax_8k_lr = lr;
            if self.keys == 8 { self.stop_practice(); }
        }
        let mut tracks=self.design.for_mode(self.keys).expect("valid mode");
        let original=tracks.clone();
        egui::CollapsingHeader::new(tr("Per-lane palette", "逐轨配色")).show(ui,|ui|{
            let reset_hint = tr("Right-click to restore the default colour", "右键恢复默认颜色");
            for (i,track) in tracks.iter_mut().enumerate(){
                ui.label(tr_format!("Lane {}", "轨道 {}", i + 1));
                ui.add_enabled_ui(matches!(self.notes, NoteArtwork::Custom),|ui|ui.horizontal(|ui|{
                    ui.selectable_value(&mut track.shape,None,tr("Default", "默认"));
                    ui.selectable_value(&mut track.shape,Some(Shape::Ball),tr("Ball", "球"));
                    ui.selectable_value(&mut track.shape,Some(Shape::Brick),tr("Brick", "砖"));
                }));
                let shape=track.shape.unwrap_or(self.design.shape);
                let mut override_note=track.note_colour.is_some();
                ui.add_enabled_ui(can_change_note_art, |ui|ui.horizontal(|ui|{
                    ui.checkbox(&mut override_note,tr("Note", "音符"));
                    if override_note{
                        let mut value=track.note_colour.unwrap_or_else(||self.design.colour(shape));
                        let reset = ui.color_edit_button_srgb(&mut value).on_hover_text(reset_hint).secondary_clicked();
                        track.note_colour = (!reset).then_some(value);
                    }else{track.note_colour=None;}
                }));
                let mut override_track=track.track_colour.is_some();
                ui.horizontal(|ui|{
                    ui.checkbox(&mut override_track,tr("Track", "轨道"));
                    if override_track{
                        let mut value=track.track_colour.unwrap_or([25,28,36]);
                        let reset = ui.color_edit_button_srgb(&mut value).on_hover_text(reset_hint).secondary_clicked();
                        track.track_colour = (!reset).then_some(value);
                    }else{track.track_colour=None;}
                });
            }
            if ui.button(tr("Reset lanes", "重置各轨道")).clicked(){tracks.fill(TrackDesign::default());}
        });
        if tracks!=original {
            if tracks.iter().all(|track|*track==TrackDesign::default()){self.design.tracks.remove(&self.keys);}
            else{self.design.tracks.insert(self.keys,tracks);}
        }
        if self.design != previous_design {
            self.note_settings.queue_save();
        }
        ui.separator();
        ui.label(tr("Additional export components", "导出组件"));
        for (label, selected) in [
            ("Gear", &mut self.components.gear),
            (tr("Judgement", "判定"), &mut self.components.judgement),
            (tr("Combo", "连击"), &mut self.components.combo),
        ] {
            ui.horizontal(|ui|{
                ui.label(format!("{label}: {}",selected.as_deref().unwrap_or(tr("Default", "默认"))));
                if ui.add_enabled(selected.is_some(),egui::Button::new(tr("Clear", "清除"))).clicked(){*selected=None;}
            });
        }
        if ui.checkbox(&mut self.independent_coolbomb, tr("Choose Coolbomb separately", "单独选择打击爆光")).changed()
            && !self.independent_coolbomb && self.category == "coolbomb"
        {
            self.category = "note";
            self.search.clear();
        }
        let effect = self.selected_coolbomb(self.notes.name()).map(|name| respect2mania::layout::component_name("coolbomb", name));
        let mut clear_effect = false;
        ui.horizontal(|ui| {
            ui.label(tr_format!("Coolbomb: {}", "打击爆光 {}", effect.unwrap_or(tr("osu! default", "osu! 默认"))));
            if self.independent_coolbomb {
                clear_effect = ui.add_enabled(effect.is_some(), egui::Button::new(tr("Clear", "清除"))).clicked();
            }
        });
        if clear_effect { self.components.coolbomb = None; }
        ui.checkbox(&mut self.components.hit_explosions,tr("Hit explosions", "击中爆光"));
        ui.checkbox(&mut self.components.stage_lights,tr("Stage lights", "轨道键光"));
        ui.checkbox(&mut self.components.decorations,tr("Include stage decorations", "导出舞台饰件"));
        ui.add_enabled_ui(self.components.decorations,|ui|{
            ui.checkbox(&mut self.unbind_decorations, tr("Unbind decorations", "取消绑定饰件"));
            if self.unbind_decorations {
                for (index, label) in [tr("Left", "左侧"), tr("Right", "右侧"), tr("Bottom", "底部")].into_iter().enumerate() {
                    let choice = &mut self.components.decoration_choices[index];
                    let selection = match choice {
                        DecorationChoice::Gear(name) => respect2mania::layout::component_name("gear", name),
                        DecorationChoice::Follow => tr("Follow Gear", "跟随 Gear"),
                        DecorationChoice::Off => tr("None", "无"),
                    };
                    egui::ComboBox::from_id_salt(("decoration", index))
                        .selected_text(format!("{label}: {selection}"))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(choice, DecorationChoice::Follow, tr("Follow Gear", "跟随 Gear"));
                            ui.selectable_value(choice, DecorationChoice::Off, tr("None", "无"));
                            if let Some(catalog) = &self.catalog {
                                for asset in &catalog["gear"] {
                                    let name = respect2mania::layout::component_name("gear", &asset.name);
                                    ui.selectable_value(choice, DecorationChoice::Gear(asset.name.clone()), name);
                                }
                            }
                        });
                }
            }
            ui.checkbox(&mut self.components.animate_sides,tr("Animate side decorations", "侧饰动画"));
            ui.checkbox(&mut self.components.animate_bottom, tr("Animate bottom decoration", "底饰动画"))
                .on_hover_text(tr("Clear to keep a still image of the bottom decoration in the OSK.", "关闭后，OSK 中的底饰使用原素材静帧。"));
            ui.checkbox(&mut self.components.short_stage_loop, tr("Short loops for long animations", "长饰件使用短循环"))
                .on_hover_text(tr("Loop only the first 8 seconds of longer stage animations at standard resolution.", "超过 8 秒的舞台动画仅循环前 8 秒，并使用标准分辨率。"));
        });
        ui.checkbox(&mut self.components.native_health,tr("Use Gear health slot (lazer)", "使用 Gear 原位血条（lazer）"))
            .on_hover_text(tr("Clear for the osu!stable health bar beside the right decoration.", "取消勾选可导出 osu!stable 使用的右侧血条。"));
        ui.separator();
        ui.label(tr("Original Fever / Clear sound presets", "Fever 和通关原音效"));
        let scan_label = if self.sound_index.is_some() {
            tr("Rescan local sound packs", "重新扫描本机音效")
        } else {
            tr("Scan local sound packs", "扫描本机音效")
        };
        if ui.add_enabled(self.aa.is_some()&&self.loading.is_none()&&self.sound_loading.is_none(),egui::Button::new(scan_label)).clicked(){
            self.start_sound_scan();
        }
        if self.sound_loading.is_some(){ui.spinner();}
        let mut preview_sound=None;
        if let Some(index)=&self.sound_index{
            for (category,label,choice) in [(SoundCategory::Fever,"Fever",&mut self.fever_sound),(SoundCategory::Clear,tr("Clear", "通关"),&mut self.clear_sound)]{
                egui::ComboBox::from_id_salt(("sounds",label)).selected_text(format!("{label} · {}",choice.as_deref().map(sound_preset_name).unwrap_or(tr("None", "无")))).show_ui(ui,|ui|{
                    ui.selectable_value(choice,None,tr("None", "无"));
                    for name in index.names(category){ui.selectable_value(choice,Some(name.to_owned()),sound_preset_name(name));}
                });
                if let Some(name)=choice.as_deref(){
                    if let Some(event) = sound_audition_controls(ui, index, category, name) {
                        preview_sound=Some((category,name.to_owned(),event));
                    }
                }
            }
        }
        if let Some((category,name,event))=preview_sound{self.start_audition(category,name,event);}
        #[cfg(feature="audio")]
        if self.audition.is_some()||self.audition_loading.is_some(){
            if ui.button(tr("Stop sound preview", "停止试听")).clicked(){self.stop_audition();self.status=tr("Sound preview stopped.", "已停止试听。").into();}
        }
    }

    fn save_note_settings(&mut self) {
        if self.note_settings.remaining_delay().is_some() {
            self.note_settings_error = self.note_settings.flush(&self.design).err().map(|error| {
                let message = tr_format!("Could not save the note palette ({error})", "无法保存音符配色（{error}）");
                eprintln!("{message}");
                message
            });
        }
    }

    fn export_controls(&mut self, ui: &mut egui::Ui, step: Option<Step>) -> (Rect, Rect) {
        let ready = self.export_loading.is_none() && self.loading.is_none();
        let skin_ready = ready && self.requested_note.is_none() && self.sound_loading.is_none()
            && self.modes.iter().any(|selected| *selected);
        let modes = ui.add_enabled_ui(onboarding::allows(step, Step::Modes), |ui| {
            ui.label(tr("Export modes", "导出键数"));
            for group in 0..2 {
                ui.horizontal(|ui| {
                    for i in group * 5..group * 5 + 5 {
                        ui.checkbox(&mut self.modes[i], format!("{}K", i + 1));
                    }
                });
            }
        }).response.rect;
        let export = ui.add_enabled_ui(onboarding::allows(step, Step::Export), |ui| {
            ui.label(tr("Skin name", "皮肤名称"));
            let default_name = self.default_skin_name();
            ui.add(egui::TextEdit::singleline(&mut self.skin_name_override).hint_text(default_name));
            let width = ui.available_width();
            let export = theme::action(tr("Export skin .osk…", "导出皮肤 .osk…")).min_size(vec2(width, 30.0));
            let export = ui.add_enabled(skin_ready, export);
            let save = skin_ready && step.is_none() && self.file_dialog.is_none()
                && ui.input_mut(|input| input.consume_shortcut(&SAVE_SHORTCUT));
            if export.clicked() || save {
                self.choose_export_file(ExportKind::Skin);
            }
        }).response.rect;
        if ui.add_enabled(ready && step.is_none(), egui::Button::new(tr("Save comparison chart .osz…", "保存对照谱 .osz…"))).clicked() {
            self.choose_export_file(ExportKind::Practice);
        }
        if let Some(task) = &self.export_loading {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                let stage = export_stage_label(task.stage);
                let seconds = task.started.elapsed().as_secs();
                ui.small(tr_format!("{stage} · {seconds} s", "{stage} · {seconds} 秒"));
            });
        }
        (modes, export)
    }
    fn input(&mut self,ctx:&egui::Context) {
        if self.practice.is_none(){return;}
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.stop_practice();
            return;
        }
        if ctx.wants_keyboard_input()||!ctx.input(|i|i.focused){self.stop_practice();return;}
        let elapsed=self.practice.as_ref().expect("active practice").0.elapsed().as_secs_f64()*1000.0;
        #[cfg(feature="audio")]
        let time=if let Some(audio)=&mut self.audio{
            match audio.time_ms(){Ok(time)=>time,Err(error)=>{self.status=error;self.stop_practice();return;}}
        }else{elapsed};
        #[cfg(not(feature="audio"))]
        let time=elapsed;
        let (_,state)=self.practice.as_mut().expect("active practice");
        let labels=practice::key_labels(self.keys).expect("valid key mode");
        for event in ctx.input(|i|i.events.clone()){
            if let egui::Event::Key{key,pressed,repeat,..}=event{
                if repeat{continue;}
                if let Some(lane)=labels.iter().position(|label|label_key(label)==Some(key)){
                    if pressed{
                        let hit=state.press(lane,time);
                        #[cfg(feature="audio")]
                        if hit{if let Some(audio)=&self.audio{audio.queue_hit();}}
                        #[cfg(not(feature="audio"))]
                        let _=hit;
                    }else{state.release(lane,time);}
                }
            }
        }
        state.advance(time);
        if time>f64::from(state.chart.duration)+500.0{self.stop_practice();}
        else{ctx.request_repaint_after(Duration::from_millis(8));}
    }
    fn preview_panel(&mut self, ui: &mut egui::Ui, step: Option<Step>) -> Option<Rect> {
        #[cfg(feature = "video")]
        {
            let enabled = step.is_none() && self.aa.is_some() && self.loading.is_none();
            let active = self.media.as_ref().map(media_preview::MediaPreview::kind);
            let mut requested = None;
            ui.horizontal_wrapped(|ui| {
                for (kind, label) in [(StageVideo::Background, tr("DJMAX BGA", "DJMAX 背景动画")), (StageVideo::Failure, tr("DJMAX failure video", "DJMAX 失败动画"))] {
                    let button = egui::SelectableLabel::new(active == Some(kind), label);
                    if ui.add_enabled(enabled, button).clicked() && active != Some(kind) { requested = Some(kind); }
                }
                if active.is_some() && ui.button(tr("Return to skin preview", "返回皮肤预览")).clicked() {
                    self.media = None;
                    ui.ctx().request_repaint();
                }
            });
            if let (Some(kind), Some(aa)) = (requested, self.aa.clone()) {
                self.stop_practice();
                self.stop_audition();
                self.suspend_osk_preview();
                self.original_gear = None;
                let schema = self.tpk.trim();
                let schema = (!schema.is_empty()).then(|| PathBuf::from(schema));
                self.media = Some(media_preview::MediaPreview::start(ui.ctx().clone(), aa, schema, kind, self.sound_enabled));
            }
            if let Some(media) = &mut self.media {
                media.show(ui);
                #[cfg(feature = "audio")]
                if media.sound_playing() { self.stop_audition(); }
                return None;
            }
        }
        let was_original = self.show_original_gear;
        let switcher = ui.add_enabled_ui(onboarding::allows(step, Step::Preview), |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.show_original_gear, false, tr("OSK preview", "OSK 预览"));
                ui.selectable_value(&mut self.show_original_gear, true, tr("DJMAX preview", "DJMAX 原版预览"));
            });
        }).response.rect;
        if was_original != self.show_original_gear {
            if self.show_original_gear {
                self.stop_practice();
                self.suspend_osk_preview();
            }
            ui.ctx().request_repaint();
        }
        ui.add_enabled_ui(step.is_none() && self.file_dialog.is_none(), |ui| {
            if self.show_original_gear {
                self.preview_original_gear(ui);
            } else {
                self.original_gear = None;
                self.preview(ui);
            }
        });
        Some(switcher)
    }

    fn preview_original_gear(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for mode in [4, 5, 6, 8] {
                ui.selectable_value(&mut self.original_gear_mode, mode, format!("{mode}B"));
            }
            let keys = practice::key_labels(self.original_gear_mode).expect("supported Gear mode");
            ui.add(egui::DragValue::new(&mut self.original_gear_speed).range(1.0..=9.0)
                .fixed_decimals(1).speed(0.1).prefix(tr("DJMAX speed ", "DJMAX 速度 ")));
            ui.small(keys.join("  "));
        });
        let speed = (self.original_gear_speed * 10.0).round() as u16;
        self.original_preview_effects.hit_explosions = self.components.hit_explosions;
        let request = self.aa.as_ref().map(|aa| {
            let note = match &self.notes {
                NoteArtwork::Original(note) => Some(note.name.as_str()),
                _ => None,
            };
            let coolbomb = self.selected_coolbomb(note).map(str::to_owned);
            original_stage::Request {
                aa: aa.clone(), schema: self.tpk.trim().to_owned(),
                gear: self.components.gear.clone(), gear_variant: self.components.gear_variant, mode: self.original_gear_mode,
                decorations: self.decoration_choices(),
                note: note.map(str::to_owned),
                judgement: self.components.judgement.clone(),
                coolbomb,
                combo: self.components.combo.clone(),
            }
        });
        if self.requested_note.is_none() && self.original_gear.as_ref().map(|preview| &preview.request) != request.as_ref() {
            self.original_gear = request.zip(self.catalog.as_ref()).and_then(|(request, catalog)| {
                original_stage::OriginalStagePreview::start(request, catalog, ui.ctx(), speed, self.original_note_colours, self.original_preview_effects)
            });
        }
        let (fever_triggered, clear_triggered) = if let Some(original) = &mut self.original_gear {
            original.show(ui, speed, &mut self.original_note_colours, &mut self.original_preview_effects, &mut self.original_demo_options);
            (original.take_fever_trigger(), original.take_clear_trigger())
        } else {
            ui.label(if self.requested_note.is_some() { tr("Loading note artwork…", "正在加载音符素材…") } else { tr("Load the DJMAX skin library.", "请加载 DJMAX 皮肤库。") });
            (false, None)
        };
        if let Some((event, name)) = clear_triggered.zip(self.clear_sound.clone()) {
            self.start_audition(SoundCategory::Clear, name, event.sound().to_owned());
        } else if fever_triggered {
            if let Some(name) = self.fever_sound.clone() {
                self.start_audition(SoundCategory::Fever, name, "fever_start".to_owned());
            }
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let waiting = self.loading.is_some() || self.requested_note.is_some() || self.pending_stage.is_some();
        let ready = !waiting && self.stage.as_ref().is_none_or(|stage| stage.scene().is_some());
        ui.horizontal(|ui| {
            ui.heading(tr("osu!mania export preview", "osu!mania 导出预览"));
            if self.practice.is_some() {
                if ui.button(tr("Stop", "停止")).clicked() { self.stop_practice(); }
            } else {
                if ui.add_enabled(ready && self.textures.len() == self.keys, egui::Button::new(tr("Practice", "试玩"))).clicked() {
                    self.start_practice();
                }
                if ui.add_enabled(ready, egui::Button::new(tr("Test hit", "试击")))
                    .on_hover_text(tr("Click a lane to test a hit. Shift-click for a lower judgement. Right-click for a miss.", "点击轨道试击。按住 Shift 点击查看 200 判定，右键查看漏键。"))
                    .clicked()
                {
                    self.preview_hit = Some(TrialHit::record(self.preview_hit, (self.keys - 1) / 2, 0));
                }
            }
            if waiting || self.stage.as_ref().is_some_and(StagePreview::loading) {
                ui.spinner().on_hover_text(tr("Updating the OSK preview", "正在更新 OSK 预览"));
            } else if self.stage.as_ref().is_some_and(StagePreview::failed)
                && ui.button(tr("Retry preview", "重试预览")).clicked()
            {
                self.retain_stage();
                ui.ctx().request_repaint();
            }
        });
        ui.add(egui::Slider::new(&mut self.speed, 1.0..=40.0).text(tr("Scroll speed", "osu! 流速")).step_by(0.1))
            .on_hover_text(tr("osu!lazer scroll speed for practice. Change the scroll speed in osu! after import.", "使用 osu!lazer 的试玩流速刻度。导入后可在 osu! 中调整。"));
        if ui.add_enabled(cfg!(feature="audio"), egui::Checkbox::new(&mut self.sound_enabled, tr("Practice audio", "试玩音频"))).changed() {
            self.stop_practice();
        }

        let layout = &self.shown_layout;
        let labels = practice::key_labels(layout.keys).unwrap();
        let widths = column_widths(layout.keys).unwrap();
        let upscroll = layout.upscroll;
        let width_sum = widths.iter().sum::<u32>() as f32;
        let size = vec2(ui.available_width().max(80.0), (ui.available_height() - 20.0).max(80.0));
        let (outer, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let (screen, scale) = export_preview::preview_screen(outer.shrink(8.0));
        let field = Rect::from_center_size(screen.center(), vec2(width_sum * scale, screen.height()));
        let map_y = |y: f64| if upscroll {
            field.bottom() - y as f32 * scale
        } else {
            field.top() + y as f32 * scale
        };
        let mut x = field.left();
        let lanes: Vec<_> = widths.iter().map(|width| {
            let left = x;
            x += *width as f32 * scale;
            Rect::from_min_max(pos2(left, field.top()), pos2(x, field.bottom()))
        }).collect();

        let missed = response.secondary_clicked();
        if ready && self.practice.is_none() && (response.clicked() || missed) {
            if let Some(lane) = response.interact_pointer_pos()
                .and_then(|point| lanes.iter().position(|rect| rect.contains(point)))
            {
                let result = if missed {
                    practice::MISS
                } else if ui.input(|input| input.modifiers.shift) {
                    2 // osu!mania 200, using the exported DJMAX 80 artwork.
                } else {
                    0
                };
                self.preview_hit = Some(TrialHit::record(self.preview_hit, lane, result));
            }
        }
        let manual = self.preview_hit
            .filter(|last| ready && last.lane < layout.keys)
            .map(|last| (last, last.age_ms()));
        if manual.is_some_and(|(last, age)| last.animates(age)) {
            ui.ctx().request_repaint_after(Duration::from_millis(8));
        }
        let practice = self.practice.as_ref().map(|(_, state)| state);
        let scene = self.stage.as_ref().and_then(StagePreview::scene).or(self.previous_stage.as_ref());
        let outer_painter = ui.painter_at(outer);
        outer_painter.rect_filled(outer, 4.0, Color32::from_rgb(14, 16, 22));
        let painter = outer_painter.with_clip_rect(screen);
        painter.rect_filled(screen, 0.0, Color32::BLACK);
        let lane_painter = painter.with_clip_rect(field);
        let hit_position = scene.map_or(405.0, |stage| stage.value("HitPosition", 405.0));
        let hit = map_y(hit_position);

        if let Some(stage) = scene { stage.paint_sides(&painter, field, scale); }
        let track_top = map_y(0.0).min(hit);
        let track_bottom = map_y(0.0).max(hit);
        let boundary = scene.and_then(|stage| stage.colour("ColourColumnLine"))
            .unwrap_or_else(|| Color32::from_white_alpha(80));
        let boundary = boundary.gamma_multiply(f32::from(boundary.a()) / 255.0);
        let line = scale * (1.48 / LEGACY_SCALE as f32);
        for (index, lane) in lanes.iter().enumerate() {
            let custom = layout.track_colours[index];
            let exported = scene.and_then(|stage| stage.colour(&format!("Colour{}", index + 1)));
            let color = custom.map(|[r, g, b]| Color32::from_rgb(r, g, b)).or(exported).unwrap_or(Color32::BLACK);
            lane_painter.rect_filled(*lane, 0.0, color);
            for edge in [lane.left(), lane.right() - line] {
                let border = Rect::from_min_max(pos2(edge, track_top), pos2(edge + line, track_bottom));
                lane_painter.rect_filled(border, 0.0, boundary);
            }
        }
        if let Some(stage) = scene { stage.paint_hint(&lane_painter, field, hit, scale, upscroll); }
        if scene.is_none_or(|stage| stage.value("JudgementLine", 1.0) != 0.0) {
            let line = Rect::from_center_size(pos2(field.center().x, hit), vec2(field.width(), scale / LEGACY_SCALE as f32));
            lane_painter.rect_filled(line, 0.0, Color32::from_white_alpha(230));
        }
        if let Some(state) = practice {
            for measure in (0..state.chart.duration).step_by(2000) {
                let time = f64::from(measure);
                let opacity = export_preview::bar_line_opacity(state.time - time);
                if opacity == 0.0 { continue; }
                let y = map_y(state.chart.y_at(time, state.time, hit_position, self.speed));
                let row = Rect::from_center_size(pos2(field.center().x, y), vec2(field.width(), scale * 0.75));
                lane_painter.rect_filled(row, 0.0, Color32::WHITE.gamma_multiply(opacity));
            }
        }
        for (index, lane) in lanes.iter().copied().enumerate() {
            let (pressed, since_release) = if let Some(state) = practice {
                (state.pressed.contains(&index), state.released.get(&index).map(|when| state.time - when))
            } else if let Some((_, age)) = manual.filter(|(last, age)| {
                last.lane == index && last.result != practice::MISS && *age < export_preview::TEST_HIT_MS
            }) {
                (age < export_preview::TEST_PRESS_MS, Some(age - export_preview::TEST_PRESS_MS))
            } else {
                (false, None)
            };
            let key_down = export_preview::key_is_down(pressed, since_release);
            if let Some(stage) = scene {
                let strength = export_preview::stage_light_strength(pressed, since_release);
                stage.paint_stage_light(&lane_painter, index, lane, scale, strength, upscroll);
                if stage.paint_key(&lane_painter, index, lane, scale, key_down, upscroll) { continue; }
            }
            let h = scale * 23.0;
            let y = if upscroll { lane.top() } else { lane.bottom() - h };
            let cap = Rect::from_min_size(pos2(lane.left(), y), vec2(lane.width(), h));
            lane_painter.rect_filled(cap, 2.0, if key_down { Color32::from_rgb(50, 126, 220) } else { Color32::from_gray(44) });
            lane_painter.text(cap.center(), egui::Align2::CENTER_CENTER, labels[index], FontId::proportional(13.0), Color32::WHITE);
        }

        let configured_width = scene.map_or(0.0, |stage| stage.value("WidthForNoteHeightScale", 0.0));
        let min_width = f64::from(widths.iter().copied().min().unwrap_or(1));
        let height_width = if configured_width > 0.0 { configured_width } else { min_width } as f32 * scale;
        let cap_height = |texture: &TextureHandle| {
            let size = texture.size_vec2();
            height_width * size.y / size.x
        };
        let paint_note = |painter: &egui::Painter, lane: Rect, texture: &TextureHandle, y: f32, flip: bool, tint: Color32| {
            let h = cap_height(texture);
            let y = if upscroll { y } else { y - h };
            let rect = Rect::from_min_size(pos2(lane.left(), y), vec2(lane.width(), h));
            export_preview::paint(painter, texture, rect, flip, tint);
        };
        let paint_hold = |lane: Rect, art: &LaneTextures, natural_head: f32, head: f32, tail: f32, holding: bool, tint: Color32| {
            let (body, clip) = export_preview::hold_bounds(
                lane, natural_head, head, tail, cap_height(&art.parts[1]), cap_height(&art.parts[3]), upscroll,
            );
            if clip.is_positive() {
                let remaining = lane_painter.with_clip_rect(clip);
                if body.is_positive() {
                    export_preview::paint(&remaining, art.body(holding), body, upscroll, tint);
                }
                paint_note(&remaining, lane, &art.parts[3], tail, !upscroll, tint);
            }
            paint_note(&lane_painter, lane, &art.parts[1], head, upscroll, tint);
        };
        if let Some(state) = practice {
            for item in state.notes.iter().rev() {
                let note = item.note;
                if item.completion.is_some_and(|end| item.missed_at.is_none() || note.end.is_none() || state.time > end + 90.0) {
                    continue;
                }
                let lane = lanes[note.lane];
                let Some(art) = self.textures.get(note.lane) else { continue };
                let y_at = |time| map_y(state.chart.y_at(f64::from(time), state.time, hit_position, self.speed));
                let natural_head = y_at(note.start);
                if let Some(end) = note.end {
                    let head = if item.pinned() && state.time >= f64::from(note.start) { hit } else { natural_head };
                    let dim = item.missed_at.map_or(0.0, |when| ((state.time - when) / 60.0).clamp(0.0, 1.0));
                    let tint = Color32::from_gray((255.0 - 86.0 * dim).round() as u8);
                    paint_hold(lane, art, natural_head, head, y_at(end), item.holding_since.is_some(), tint);
                } else {
                    paint_note(&lane_painter, lane, &art.parts[0], natural_head, upscroll, Color32::WHITE);
                }
            }
        } else {
            for (index, lane) in lanes.iter().copied().enumerate() {
                let Some(art) = self.textures.get(index) else { continue };
                let y = 130.0 + 16.0 * index as f64;
                if index == 1 {
                    let head = map_y(y + 95.0);
                    paint_hold(lane, art, head, head, map_y(y - 40.0), false, Color32::WHITE);
                } else {
                    paint_note(&lane_painter, lane, &art.parts[0], map_y(y), upscroll, Color32::WHITE);
                }
            }
        }

        if let Some(stage) = scene {
            stage.paint_foreground(&painter, field, scale, upscroll);
            let health = practice.map_or_else(
                || manual.map_or(1.0, |(last, _)| last.health),
                |state| state.health,
            ) as f32;
            stage.paint_health(&painter, field, scale, health);
            let judgement = pos2(field.center().x, map_y(stage.value("ScorePosition", 300.0)));
            let combo = pos2(field.center().x, map_y(stage.value("ComboPosition", 140.0)));
            if let Some(state) = practice {
                stage.paint_practice_effects(&painter, &lanes, hit, state);
                stage.paint_combo(
                    &painter, combo, scale, state.combo, state.combo_before_break,
                    state.time - state.combo_at,
                );
                if let Some(last) = state.last_hit {
                    stage.paint_judgement(&painter, last.result, judgement, scale, state.time - last.time);
                }
            } else if let Some((last, age)) = manual {
                if last.result != practice::MISS && age < export_preview::TEST_HIT_MS {
                    stage.paint_hit(&painter, lanes[last.lane], hit, age);
                }
                stage.paint_combo(&painter, combo, scale, last.combo, last.before_break, age);
                stage.paint_judgement(&painter, last.result, judgement, scale, age);
            }
        }
        let mut caption = format!("{}K  ·  {}", layout.keys, labels.join("  "));
        if layout.client_notes { caption.push_str(tr("  ·  osu! default notes", "  ·  osu! 默认音符")); }
        if let Some(state) = practice {
            caption.push_str(&format!("  ·  {}x  ·  HP {:.0}%", state.combo, state.health * 100.0));
            if let Some(offset) = state.last_hit.and_then(|hit| hit.offset) {
                caption.push_str(&format!("  ·  {offset:+.0} ms"));
            }
        }
        ui.centered_and_justified(|ui| { ui.small(caption); });
    }

    fn finish_smoke(&mut self,ctx:&egui::Context) {
        if self.smoke.is_none(){return;}
        #[cfg(feature="audio-null-probe")]
        {
            if self.smoke_audio.is_none(){
                let chart=practice::practice_chart(4).expect("synthetic chart");
                let playback=respect2mania_audio::Playback::test_null(&chart).unwrap_or_else(|error|{eprintln!("GUI null audio start failed: {error}");std::process::exit(1);});
                self.smoke_audio=Some((Instant::now(),playback));
            }
            let (start,playback)=self.smoke_audio.as_mut().unwrap();
            if start.elapsed()<Duration::from_millis(500){ctx.request_repaint_after(Duration::from_millis(20));return;}
            let time=playback.time_ms().unwrap_or_else(|error|{eprintln!("GUI null audio clock failed: {error}");std::process::exit(1);});
            if time<100.0||playback.callbacks()<2{eprintln!("GUI null audio callback did not advance");std::process::exit(1);}
        }
        self.smoke_frames+=1;
        if self.smoke_frames<3{ctx.request_repaint();return;}
        let report=self.smoke.take().unwrap();
        let result=(||->Result<(),Box<dyn std::error::Error>>{
            if self.textures.len()!=self.keys{return Err("preview textures missing".into());}
            let parent=report.parent().unwrap_or(Path::new("."));
            std::fs::create_dir_all(parent)?;
            let skin=custom_skin(&[4,5,6,8],&self.design,false)?;
            write_skin(&skin,&parent.join("gui-custom.osk"),"GUI smoke","Respect2Mania")?;
            practice::write_practice_chart(&practice::practice_chart(5)?,&parent.join("gui-practice.osz"))?;
            if self.smoke_original{
                let NoteArtwork::Original(original) = &self.notes else { return Err("Original fixture not loaded".into()); };
                let skin=original_note_skin(&original.source,&(1..=10).collect::<Vec<_>>(),&self.design,false,self.use_8k_lr())?;
                write_skin(&skin,&parent.join("gui-original.osk"),"Original GUI fixture","Respect2Mania")?;
            }
            let mut message=if self.smoke_original{"pass: original prefab, native GUI preview textures, original OSK and synthetic practice OSZ\n".to_owned()}else{"pass: native window, three update frames, preview textures, custom OSK and practice OSZ\n".to_owned()};
            if cfg!(feature="audio-null-probe"){message.push_str("pass: explicitly compiled null-audio test, callback clock advanced (not real playback)\n");}
            std::fs::write(&report,message)?;
            Ok(())
        })();
        if let Err(e)=result{eprintln!("GUI smoke failed: {e}");std::process::exit(1);}
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
fn label_key(label:&str)->Option<Key>{
    Some(match label{"A"=>Key::A,"S"=>Key::S,"D"=>Key::D,"F"=>Key::F,"V"=>Key::V,"N"=>Key::N,
        "J"=>Key::J,"K"=>Key::K,"L"=>Key::L,";"=>Key::Semicolon,"Space"=>Key::Space,_=>return None})
}
impl eframe::App for Workbench{
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame){
        self.poll_load(ctx);self.poll_original(ctx);self.poll_export(ctx);self.poll_sound_scan(ctx);self.poll_audition(ctx);
        if self.export_loading.is_some() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = tr(
                "Export in progress. Close the window after it finishes.",
                "正在导出，请等导出结束后再关闭窗口。",
            ).into();
        }
        if self.file_dialog.is_none() {
            if let Some(Err(error)) = self.guide.keyboard(ctx) {
                self.status = tr_format!("Could not save guide completion ({error})", "无法保存引导完成状态（{error}）");
            }
        }
        egui::TopBottomPanel::top("header").show(ctx,|ui|{
            ui.horizontal(|ui| {
                ui.heading("Respect2Mania");
                ui.label(tr(concat!("v", env!("CARGO_PKG_VERSION"), " · Rust dev"), concat!("v", env!("CARGO_PKG_VERSION"), " · Rust 开发版")));
                let available = self.guide.step().is_none();
                let guide = ui.add_enabled(available, egui::Button::new(tr("Getting started", "使用引导")));
                self.guide.restore_focus(&guide);
                if guide.clicked() {
                    self.stop_practice();
                    self.stop_audition();
                    self.original_gear = None;
                    #[cfg(feature = "video")]
                    { self.media = None; }
                    self.guide.start(ctx);
                }
                let repo = respect2mania::layout::REPOSITORY_URL;
                ui.add_enabled_ui(available, |ui| {
                    ui.hyperlink_to(tr("Manual", "说明书"), format!("{repo}/blob/dev/docs/rust-user-guide.md"));
                    ui.hyperlink_to("GitHub", repo);
                    ui.hyperlink_to(tr("Report an issue", "反馈问题"), format!("{repo}/issues"));
                });
            });
        });
        let step = self.guide.step();
        egui::TopBottomPanel::bottom("status").show(ctx,|ui|{ui.label(&self.status);});
        let (locate, library) = egui::SidePanel::left("library").default_width(250.0)
            .show(ctx, |ui| self.left(ui, step)).inner;
        let (modes, export) = egui::SidePanel::right("export").default_width(320.0).min_width(234.0)
            .show(ctx, |ui| {
                let footer = egui::TopBottomPanel::bottom("export controls").show_inside(ui, |ui| self.export_controls(ui, step));
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_enabled_ui(step.is_none(), |ui| self.right(ui));
                });
                footer.inner
            }).inner;
        #[cfg(feature = "video")]
        let show_stage = self.media.is_none();
        #[cfg(not(feature = "video"))]
        let show_stage = true;
        if show_stage && !self.show_original_gear {
            if step.is_none() { self.input(ctx); }
            self.update_osk_preview(ctx);
            if self.requested_note.is_none() && self.pending_stage.is_none()
                && self.stage.as_ref().is_none_or(|stage| stage.scene().is_some())
            {
                self.animate_notes(ctx);
            }
        }
        let preview = egui::CentralPanel::default().show(ctx, |ui| self.preview_panel(ui, step)).inner;
        if self.file_dialog.is_some() {
            self.poll_file_dialog(ctx);
        } else if let Some(Err(error)) = self.guide.show(ctx, Anchors { locate, library, preview, modes, export }) {
            self.status = tr_format!("Could not save guide completion ({error})", "无法保存引导完成状态（{error}）");
        }
        if let Some(delay) = self.note_settings.remaining_delay() {
            if delay.is_zero() {
                self.save_note_settings();
            } else {
                ctx.request_repaint_after(delay);
            }
        }
        self.finish_smoke(ctx);
    }
    #[cfg(not(windows))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_note_settings();
    }

    #[cfg(windows)]
    fn on_exit(&mut self) {
        self.save_note_settings();
    }
}
fn window_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(Vec2::new(1120.0, 760.0))
            .with_min_inner_size(Vec2::new(900.0, 540.0)),
        #[cfg(windows)]
        wgpu_options: windows_graphics(),
        ..Default::default()
    }
}

#[cfg(windows)]
fn windows_graphics() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};

    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(WgpuSetupCreateNew {
            instance_descriptor: wgpu::InstanceDescriptor {
                backends: wgpu::Backends::DX12,
                ..Default::default()
            },
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn main()->eframe::Result{
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    if args.len()==1&&args[0]=="--version"{println!("Respect2Mania GUI v{} (Rust dev)",env!("CARGO_PKG_VERSION"));return Ok(());}
    let (smoke, fixture, options) = match args.as_slice() {
        [flag, report] if flag == "--smoke" => (Some(PathBuf::from(report)), None, None),
        [flag, report, bundle] if flag == "--smoke-original" => (Some(PathBuf::from(report)), Some(PathBuf::from(bundle)), None),
        _ => match respect2mania_unity_probe::export_cli::run(&args) {
            Ok(Some(options)) => (None, None, Some(options)),
            Ok(None) => return Ok(()),
            Err(error) => { eprintln!("{error}"); std::process::exit(1); }
        },
    };
    eframe::run_native("Respect2Mania Rust dev", window_options(), Box::new(move |cc| {
        let mut app = Workbench::new(cc, smoke, fixture);
        if let Some(options) = options {
            if let Some(path) = options.tpk { app.tpk = path.to_string_lossy().into_owned(); }
            if let Some(path) = options.game {
                app.game = path.to_string_lossy().into_owned();
                app.start_load(Some(path));
            } else {
                app.start_load(None);
            }
        }
        Ok(Box::new(app))
    }))
}
