//! Native GUI development workbench. Original note extraction uses the bounded asset adapter.
mod export_preview;
mod demo_playback;
mod interlude_preview;
mod opening_preview;
mod original_stage;
mod skin_library;
mod onboarding;
mod theme;
#[cfg(feature = "video")]
mod media_preview;

use eframe::egui::{self, Color32, ColorImage, FontId, Key, Rect, TextureHandle, Vec2, pos2, vec2};
use egui_file_dialog::{DialogState, FileDialog};
use export_preview::{ExportPreview, PreviewRequest, StagePreview, TrialHit};
use onboarding::{Anchors, Guide, Step};
#[cfg(feature = "video")]
use respect2mania_unity_probe::stage_video::StageVideo;
use respect2mania::{
    catalog::{self, Catalog}, gear::LEGACY_SCALE, layout::column_widths, note_design::{self, Lane, NoteDesign, Shape, TrackDesign},
    original_notes::{prepare_original_notes, SourceLanes},
    osk::{custom_skin, original_note_skin, write_skin, write_skin_file}, practice::{self, PracticeState}, steam,
};
use respect2mania_unity_probe::{AssetStore,selection::{Components,DecorationChoice},sounds::{self,SoundIndex,Category as SoundCategory}};
use std::{path::{Path, PathBuf}, sync::{mpsc,Arc}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

type LoadResult = Result<(PathBuf, PathBuf, Catalog), String>;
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

fn file_picker(title: &str, directory: PathBuf) -> FileDialog {
    FileDialog::new()
        .as_modal(true)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .title(title)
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
    export_loading: Option<mpsc::Receiver<Result<(PathBuf,Vec<String>),String>>>,
    tpk: String,
    loading: Option<mpsc::Receiver<LoadResult>>,
    search: String,
    category: &'static str,
    skin_library: skin_library::SkinLibrary,
    guide: Guide,
    design: NoteDesign,
    modes: [bool;10],
    keys: usize,
    upscroll: bool,
    name: String,
    custom_name: bool,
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
        // Use installed system fonts as fallbacks; never distribute a full CJK font.
        let candidates = [
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\simsun.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                let mut fonts = egui::FontDefinitions::default();
                fonts.font_data.insert("system-cjk".into(), egui::FontData::from_owned(bytes).into());
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts.families.entry(family).or_default().push("system-cjk".into());
                }
                cc.egui_ctx.set_fonts(fonts);
                break;
            }
        }
        let smoke_original=fixture.is_some();
        let notes = fixture.map_or(NoteArtwork::Custom, |path| {
            NoteArtwork::Original(original_from_fixture(&path).unwrap_or_else(|error| {
                eprintln!("Original fixture failed: {error}");
                std::process::exit(1);
            }))
        });
        let mut components = Components::default();
        components.gear_variant.seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        Self {
            game: String::new(), catalog: None, aa:None, notes, components, unbind_decorations: false, independent_coolbomb: false, sound_index:None,sound_loading:None,fever_sound:None,clear_sound:None,#[cfg(feature="audio")] audition:None,#[cfg(feature="audio")] audition_loading:None,requested_note:None,original_loading:None, export_loading:None,
            tpk:String::new(),loading: None, search: String::new(),
            category: "note", skin_library: Default::default(), guide: Guide::new(smoke.is_none()), design: NoteDesign::default(),
            modes: std::array::from_fn(|i| matches!(i+1,4|5|6|8)), keys: 4, upscroll: false,
            name: "Respect2Mania Custom".into(), last_save_directory: None, file_dialog: None,
            custom_name: false,
            status: "Load your local DJMAX installation to browse original skins.".into(),
            preview_key: None, textures: Vec::new(),
            shown_layout: PreviewLayout::new(4, false, false, &NoteDesign::default()),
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
        self.status = "Reading local catalog…".into();
        std::thread::spawn(move || {
            let result = (|| {
                let install = match path {
                    Some(path) if path.as_os_str().is_empty() => {
                        return Err("Enter a game or Steam directory.".into());
                    }
                    Some(path) => steam::manual_installation(&path).map_err(|e| e.to_string())?,
                    None => steam::find_installation().ok_or("Steam installation not found")?,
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
                    self.status = "DJMAX skin library loaded.".into();
                }
            }
            Ok(Err(error)) => { self.status = error; self.loading = None; }
            Err(mpsc::TryRecvError::Disconnected) => { self.status = "Catalog worker stopped.".into(); self.loading = None; }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
        }
    }
    fn start_sound_scan(&mut self){
        if self.sound_loading.is_some()||self.loading.is_some(){return;}
        self.stop_audition();
        let Some(aa)=self.aa.clone()else{self.status="Load the local game catalog first.".into();return;};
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
            Ok(Err(error))=>{self.status=format!("Sound scan failed: {error}");self.sound_loading=None;}
            Err(mpsc::TryRecvError::Disconnected)=>{self.status="Sound scan stopped".into();self.sound_loading=None;}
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
            self.status=format!("Decoding {name}: {event}…");
            std::thread::spawn(move||{
                let result=index.read(category,&name,&event).and_then(|ogg|respect2mania_audio::decode_vorbis(&ogg));
                let _=send.send(result);
            });
        }
        #[cfg(not(feature="audio"))]
        {let _=(category,name,event);self.status="This build has no audio backend.".into();}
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
                            Ok(playback)=>{self.audition=Some(playback);self.status=format!("Playing original sound | {info}");}
                            Err(error)=>self.status=format!("Audio output failed: {error}"),
                        }
                    }
                    Ok(Err(error))=>{self.audition_loading=None;self.status=format!("Sound audition failed: {error}");}
                    Err(mpsc::TryRecvError::Disconnected)=>{self.audition_loading=None;self.status="Sound decoder stopped".into();}
                    Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(Duration::from_millis(40)),
                }
            }
            if let Some(playback)=&mut self.audition{
                let result=playback.time_ms();
                match result{
                    Ok(time) if playback.duration_ms().is_some_and(|end|time>=end)=>{
                        self.audition=None;self.status="Sound preview finished.".into();
                    }
                    Ok(_)=>ctx.request_repaint_after(Duration::from_millis(40)),
                    Err(error)=>{self.audition=None;self.status=format!("Audio output failed: {error}");}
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
                Err(error)=>{self.status=format!("Practice started in silence because audio could not start ({error}).");}
            }
            #[cfg(not(feature="audio"))]
            {self.status="This build has no audio backend; use silent practice.".into();return;}
        }
        self.practice=Some((Instant::now(),PracticeState::new(chart)));
    }
    fn set_notes(&mut self, notes: NoteArtwork) {
        self.requested_note = None;
        self.notes = notes;
        self.preview_key = None;
        self.stop_practice();
        self.update_default_name();
    }

    fn select_note(&mut self, name: String) {
        if self.notes.name() == Some(&name) {
            self.requested_note = None;
            self.status = format!("Active note: {name}");
            return;
        }
        self.status = format!("Loading original note {name}…");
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
            self.status = format!("Note {name} could not be found in the local library.");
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
                    self.status = format!("Original note loaded: {}", note.name);
                    self.set_notes(NoteArtwork::Original(note));
                }
                Err(error) => self.status = format!("Could not load {}: {error}", load.name),
            }
        }
        self.start_requested_note();
    }
    fn poll_export(&mut self,ctx:&egui::Context){
        let Some(recv)=&self.export_loading else{return;};
        match recv.try_recv(){
            Ok(result)=>{self.export_loading=None;self.status=match result{Ok((path,warnings))=>if warnings.is_empty(){format!("Saved {}",path.display())}else{format!("Saved {} | {}",path.display(),warnings.join("; "))},Err(error)=>format!("Export failed: {error}")};}
            Err(mpsc::TryRecvError::Disconnected)=>{self.export_loading=None;self.status="Export worker stopped.".into();}
            Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(Duration::from_millis(40)),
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
                Err(error)=>{self.status=format!("Preview failed: {error}");self.textures.clear();self.stop_practice();self.preview_key=Some((self.keys,self.design.clone(),lr));return;}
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

    fn clear_stage(&mut self) {
        self.pending_stage = None;
        self.previous_stage = None;
        self.stage = None;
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
                    self.status = format!("Stage preview: {error}");
                    false
                }
            };
            if stage.scene().is_none() { return; }
            became_visible
        } else {
            true
        };
        if recovered && self.status.starts_with("Stage preview: ") {
            self.status = "OSK preview ready.".into();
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
            _ => None,
        }
    }

    fn select_component(&mut self, name: Option<String>) {
        match self.category{
            "note" => match name {
                None => {
                    self.set_notes(NoteArtwork::Client);
                    self.status = "Using osu!mania's note artwork.".into();
                }
                Some(name) if name == catalog::CUSTOM_NOTE => {
                    self.set_notes(NoteArtwork::Custom);
                    self.show_original_gear = false;
                    self.status = "Using custom notes.".into();
                }
                Some(name) => self.select_note(name),
            },
            "gear" => self.components.gear = name,
            "judgement" => self.components.judgement = name,
            "coolbomb" if self.independent_coolbomb => self.components.coolbomb = name,
            "combo" => self.components.combo = name,
            _=>return,
        }
        self.update_default_name();
    }

    fn cycle_component(&mut self, forward: bool) {
        let Some(catalog) = &self.catalog else { return };
        let mut names = vec![None];
        if self.category == "note" { names.push(Some(catalog::CUSTOM_NOTE)); }
        names.extend(catalog[self.category].iter().map(|asset| Some(asset.name.as_str())));
        let current = names.iter().position(|&name| name == self.current_asset()).unwrap_or(0);
        let step = if forward { 1 } else { names.len() - 1 };
        let name = names[(current + step) % names.len()].map(str::to_owned);
        self.search.clear();
        self.select_component(name);
    }

    fn update_default_name(&mut self){
        if self.custom_name { return; }
        self.name=respect2mania::layout::automatic_skin_name(self.components.gear.as_deref(),self.notes.name(),self.components.judgement.as_deref(),self.components.combo.as_deref());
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
        let mut dialog = file_picker("Choose DJMAX, aa or Steam directory", directory);
        dialog.pick_directory();
        self.stop_practice();
        self.file_dialog = Some((FileAction::LoadGame, dialog));
    }

    fn choose_export_file(&mut self, kind: ExportKind) {
        let (title, label, extension, filename) = match kind {
            ExportKind::Skin => (
                "Export osu!mania skin",
                "osu! skin",
                "osk",
                respect2mania::layout::skin_filename(&self.name),
            ),
            ExportKind::Practice => (
                "Save osu!mania comparison chart",
                "osu! beatmap",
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
        let (keys,upscroll,name)=(self.keys,self.upscroll,self.name.clone());
        let (send,recv)=mpsc::channel();self.export_loading=Some(recv);self.status="Exporting…".into();
        std::thread::spawn(move||{
            let result=(||->Result<(PathBuf,Vec<String>),String>{
                if matches!(kind, ExportKind::Practice) {
                    return practice::write_practice_chart(&practice::practice_chart(keys).map_err(|e|e.to_string())?,&path).map(|path|(path,vec![])).map_err(|e|e.to_string());
                }
                let mut skin = match notes {
                    NoteArtwork::Original(original) => original_note_skin(&original.source, &modes, &design, upscroll, components.djmax_8k_lr),
                    NoteArtwork::Custom => custom_skin(&modes, &design, upscroll),
                    NoteArtwork::Client => respect2mania::osk::default_note_skin(&modes, upscroll),
                }.map_err(|e|e.to_string())?;
                let mut warnings=Vec::new();
                if components.needs_assets(){
                    let aa=aa.as_deref().ok_or("Load the game catalog before exporting components")?;
                    let catalog=catalog.as_ref().ok_or("Game catalog missing")?;
                    let mut store=AssetStore::new();
                    if !tpk.is_empty(){store.load_tpk(Path::new(&tpk))?;}
                    warnings=components.apply(&mut store,aa,catalog,&mut skin)?;
                    for warning in &warnings{eprintln!("{warning}");}
                }else{
                    if !components.hit_explosions{respect2mania::skin_effects::disable_hit_explosions(&mut skin);}
                    if !components.stage_lights{respect2mania::gear::disable_stage_lights(&mut skin);}
                }
                if fever_sound.is_some()||clear_sound.is_some(){
                    let index=sound_index.as_ref().ok_or("Scan local sound packs before export")?;
                    index.add_to_skin(&mut skin,fever_sound.as_deref(),clear_sound.as_deref())?;
                }
                write_skin_file(&skin,&path,&name,"Respect2Mania").map(|path|(path,warnings)).map_err(|e|e.to_string())
            })();
            let _=send.send(result);
        });
    }
    fn left(&mut self, ui: &mut egui::Ui, step: Option<Step>) -> (Rect, Rect) {
        ui.heading("Local skin library");
        let locate = ui.add_enabled_ui(onboarding::allows(step, Step::Locate), |ui| {
            ui.label("DJMAX / aa / Steam directory");
            ui.text_edit_singleline(&mut self.game);
            ui.horizontal_wrapped(|ui| {
                let ready = self.loading.is_none() && self.original_loading.is_none();
                if ui.add_enabled(ready, egui::Button::new("Auto detect")).clicked() {
                    self.start_load(None);
                }
                if ui.add_enabled(ready, egui::Button::new("Choose folder…")).clicked() {
                    self.choose_game_directory();
                }
                if ui.add_enabled(ready, egui::Button::new("Load path")).clicked() {
                    self.start_load(Some(PathBuf::from(self.game.trim())));
                }
            });
            if self.loading.is_some() {
                ui.spinner();
            }
        }).response.rect;
        ui.separator();
        ui.add_enabled_ui(step.is_none(), |ui| {
            egui::CollapsingHeader::new("Advanced library options").show(ui, |ui| {
                ui.label("Optional local TPK path");
                ui.text_edit_singleline(&mut self.tpk);
            });
        });
        let library = ui.add_enabled_ui(onboarding::allows(step, Step::Library), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (category, label) in [
                    ("note", "Notes"), ("gear", "Gear"), ("judgement", "Judgement"),
                    ("combo", "Combo"), ("coolbomb", "Coolbomb"),
                ] {
                    if category == "coolbomb" && !self.independent_coolbomb { continue; }
                    if ui.selectable_label(self.category == category, label).clicked() && self.category != category {
                        self.category = category;
                        self.search.clear();
                    }
                }
            });
            let search_hint = if self.category == "note" { "Search name, 球 or 砖" } else { "Search skins" };
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(search_hint));
            let ready = self.loading.is_none();
            ui.add_enabled_ui(ready, |ui| {
                let picked = self.current_asset().map(str::to_owned);
                let summary = picked.as_deref().map_or("osu! default", |name| {
                    if name == catalog::CUSTOM_NOTE { "Custom notes" }
                    else { respect2mania::layout::component_name(self.category, name) }
                });
                if self.catalog.is_some() {
                    ui.horizontal(|ui| {
                        let previous = ui.button("‹").on_hover_text("Previous component").clicked();
                        let width = (ui.available_width() - 27.0).max(0.0);
                        let pending = self.category == "note" && self.requested_note.is_some();
                        let title = if pending { format!("Loading {summary}…").into() } else { std::borrow::Cow::Borrowed(summary) };
                        ui.add_sized(vec2(width, 18.0), egui::Label::new(title.as_ref()).truncate());
                        let next = ui.button("›").on_hover_text("Next component").clicked();
                        if previous || next { self.cycle_component(next); }
                    });
                }
                if self.category == "note" && ui.selectable_label(
                    matches!(self.notes, NoteArtwork::Custom) && self.requested_note.is_none(),
                    "Custom notes",
                ).clicked() {
                    self.select_component(Some(catalog::CUSTOM_NOTE.into()));
                }
                if self.catalog.is_some() && ui.selectable_label(self.current_asset().is_none(), "osu! default").clicked() {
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
                    ui.small("Load your local game to browse its catalog.");
                }
            });
        }).response.rect.intersect(ui.clip_rect());
        (locate, library)
    }
    fn right(&mut self,ui:&mut egui::Ui) {
        ui.heading("Note export");
        ui.add_enabled_ui(matches!(self.notes, NoteArtwork::Custom),|ui|{
        ui.horizontal(|ui|{
            ui.selectable_value(&mut self.design.shape,Shape::Ball,"Ball");
            ui.selectable_value(&mut self.design.shape,Shape::Brick,"Brick");
        });
        ui.horizontal(|ui|{ui.label("Ball");ui.color_edit_button_srgb(&mut self.design.ball_colour);});
        ui.horizontal(|ui|{ui.label("Brick");ui.color_edit_button_srgb(&mut self.design.brick_colour);});
        });
        ui.add(egui::Slider::new(&mut self.design.scale,50..=100).text("Size %"));
        ui.checkbox(&mut self.upscroll,"Upscroll");
        ui.separator();
        ui.label("Preview / practice keys");
        let old=self.keys;
        ui.add(egui::Slider::new(&mut self.keys,1..=10));
        if old!=self.keys{self.stop_practice();}
        let supports_lr = self.supports_8k_lr();
        let mut lr = self.use_8k_lr();
        if ui.add_enabled(supports_lr, egui::Checkbox::new(&mut lr, "Use DJMAX L/R artwork in 8K"))
            .on_hover_text("Use L/R textures in the two outer lanes. All eight osu!mania lanes have equal widths.")
            .on_disabled_hover_text("The selected note has no loadable 8B L/R artwork.").changed()
        {
            self.components.djmax_8k_lr = lr;
            if self.keys == 8 { self.stop_practice(); }
        }
        let mut tracks=self.design.for_mode(self.keys).expect("valid mode");
        let original=tracks.clone();
        egui::CollapsingHeader::new("Per-lane palette").show(ui,|ui|{
            for (i,track) in tracks.iter_mut().enumerate(){
                ui.label(format!("Lane {}",i+1));
                ui.add_enabled_ui(matches!(self.notes, NoteArtwork::Custom),|ui|ui.horizontal(|ui|{
                    ui.selectable_value(&mut track.shape,None,"Default");
                    ui.selectable_value(&mut track.shape,Some(Shape::Ball),"Ball");
                    ui.selectable_value(&mut track.shape,Some(Shape::Brick),"Brick");
                }));
                let shape=track.shape.unwrap_or(self.design.shape);
                let mut override_note=track.note_colour.is_some();
                ui.horizontal(|ui|{
                    ui.checkbox(&mut override_note,"Note");
                    if override_note{
                        let mut value=track.note_colour.unwrap_or_else(||self.design.colour(shape));
                        ui.color_edit_button_srgb(&mut value);
                        track.note_colour=Some(value);
                    }else{track.note_colour=None;}
                });
                let mut override_track=track.track_colour.is_some();
                ui.horizontal(|ui|{
                    ui.checkbox(&mut override_track,"Track");
                    if override_track{
                        let mut value=track.track_colour.unwrap_or([25,28,36]);
                        ui.color_edit_button_srgb(&mut value);track.track_colour=Some(value);
                    }else{track.track_colour=None;}
                });
            }
            if ui.button("Reset lanes").clicked(){tracks.fill(TrackDesign::default());}
        });
        if tracks!=original {
            if tracks.iter().all(|track|*track==TrackDesign::default()){self.design.tracks.remove(&self.keys);}
            else{self.design.tracks.insert(self.keys,tracks);}
        }
        ui.separator();
        ui.label("Additional export components");
        let mut cleared = false;
        for (label, selected) in [
            ("Gear", &mut self.components.gear),
            ("Judgement", &mut self.components.judgement),
            ("Combo", &mut self.components.combo),
        ] {
            ui.horizontal(|ui|{
                ui.label(format!("{label}: {}",selected.as_deref().unwrap_or("Default")));
                if ui.add_enabled(selected.is_some(),egui::Button::new("Clear")).clicked(){*selected=None;cleared=true;}
            });
        }
        if cleared { self.update_default_name(); }
        if ui.checkbox(&mut self.independent_coolbomb, "Choose Coolbomb separately").changed()
            && !self.independent_coolbomb && self.category == "coolbomb"
        {
            self.category = "note";
            self.search.clear();
        }
        let effect = self.selected_coolbomb(self.notes.name()).map(|name| respect2mania::layout::component_name("coolbomb", name));
        let mut clear_effect = false;
        ui.horizontal(|ui| {
            ui.label(format!("Coolbomb: {}", effect.unwrap_or("osu! default")));
            if self.independent_coolbomb {
                clear_effect = ui.add_enabled(effect.is_some(), egui::Button::new("Clear")).clicked();
            }
        });
        if clear_effect { self.components.coolbomb = None; }
        ui.checkbox(&mut self.components.hit_explosions,"Hit explosions");
        ui.checkbox(&mut self.components.stage_lights,"Stage lights");
        ui.checkbox(&mut self.components.decorations,"Include stage decorations");
        ui.add_enabled_ui(self.components.decorations,|ui|{
            ui.checkbox(&mut self.unbind_decorations, "Unbind decorations");
            if self.unbind_decorations {
                for (index, label) in ["Left", "Right", "Bottom"].into_iter().enumerate() {
                    let choice = &mut self.components.decoration_choices[index];
                    let selection = match choice {
                        DecorationChoice::Gear(name) => respect2mania::layout::component_name("gear", name),
                        _ => choice.label(),
                    };
                    egui::ComboBox::from_id_salt(("decoration", index))
                        .selected_text(format!("{label}: {selection}"))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(choice, DecorationChoice::Follow, "Follow Gear");
                            ui.selectable_value(choice, DecorationChoice::Off, "None");
                            if let Some(catalog) = &self.catalog {
                                for asset in &catalog["gear"] {
                                    let name = respect2mania::layout::component_name("gear", &asset.name);
                                    ui.selectable_value(choice, DecorationChoice::Gear(asset.name.clone()), name);
                                }
                            }
                        });
                }
            }
            ui.checkbox(&mut self.components.animate_sides,"Animate side decorations");
        });
        ui.checkbox(&mut self.components.native_health,"Use Gear health slot (lazer)")
            .on_hover_text("Clear for the osu!stable health bar beside the right decoration.");
        ui.separator();
        ui.label("Original Fever / Clear sound presets");
        let scan_label = if self.sound_index.is_some() { "Rescan local sound packs" } else { "Scan local sound packs" };
        if ui.add_enabled(self.aa.is_some()&&self.loading.is_none()&&self.sound_loading.is_none(),egui::Button::new(scan_label)).clicked(){
            self.start_sound_scan();
        }
        if self.sound_loading.is_some(){ui.spinner();}
        let mut preview_sound=None;
        if let Some(index)=&self.sound_index{
            for (category,label,choice) in [(SoundCategory::Fever,"Fever",&mut self.fever_sound),(SoundCategory::Clear,"Clear",&mut self.clear_sound)]{
                egui::ComboBox::from_id_salt(("sounds",label)).selected_text(format!("{label}: {}",choice.as_deref().unwrap_or("None"))).show_ui(ui,|ui|{
                    ui.selectable_value(choice,None,"None");
                    for name in index.names(category){ui.selectable_value(choice,Some(name.to_owned()),name);}
                });
                if let Some(name)=choice.as_deref(){
                    if let Ok(events)=index.events(category,name){
                        ui.horizontal_wrapped(|ui|{
                            for event in events{
                                if ui.add_enabled(cfg!(feature="audio"),egui::Button::new(format!("Play {event}"))).clicked(){
                                    preview_sound=Some((category,name.to_owned(),event.to_owned()));
                                }
                            }
                        });
                    }
                }
            }
        }
        if let Some((category,name,event))=preview_sound{self.start_audition(category,name,event);}
        #[cfg(feature="audio")]
        if self.audition.is_some()||self.audition_loading.is_some(){
            if ui.button("Stop sound preview").clicked(){self.stop_audition();self.status="Sound preview stopped.".into();}
        }
        ui.small("Export preserves Ogg bytes; audition decodes local Vorbis to native-rate mono/stereo PCM.");
    }

    fn export_controls(&mut self, ui: &mut egui::Ui, step: Option<Step>) -> (Rect, Rect) {
        let ready = self.export_loading.is_none() && self.loading.is_none();
        let skin_ready = ready && self.requested_note.is_none() && self.sound_loading.is_none();
        let modes = ui.add_enabled_ui(onboarding::allows(step, Step::Modes), |ui| {
            ui.label("Export modes");
            for group in 0..2 {
                ui.horizontal(|ui| {
                    for i in group * 5..group * 5 + 5 {
                        ui.checkbox(&mut self.modes[i], format!("{}K", i + 1));
                    }
                });
            }
        }).response.rect;
        let export = ui.add_enabled_ui(onboarding::allows(step, Step::Export), |ui| {
            ui.label("Skin name");
            if ui.text_edit_singleline(&mut self.name).changed() {
                self.custom_name = !self.name.trim().is_empty();
                self.update_default_name();
            }
            let width = ui.available_width();
            let export = theme::action("Export skin .osk…").min_size(vec2(width, 30.0));
            if ui.add_enabled(skin_ready, export).clicked() {
                self.choose_export_file(ExportKind::Skin);
            }
        }).response.rect;
        if ui.add_enabled(ready && step.is_none(), egui::Button::new("Save comparison chart .osz…")).clicked() {
            self.choose_export_file(ExportKind::Practice);
        }
        if self.export_loading.is_some() {
            ui.spinner();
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
                for (kind, label) in [(StageVideo::Background, "DJMAX BGA"), (StageVideo::Failure, "DJMAX failure video")] {
                    let button = egui::SelectableLabel::new(active == Some(kind), label);
                    if ui.add_enabled(enabled, button).clicked() && active != Some(kind) { requested = Some(kind); }
                }
                if active.is_some() && ui.button("Return to skin preview").clicked() { self.media = None; }
            });
            if let (Some(kind), Some(aa)) = (requested, self.aa.clone()) {
                self.stop_practice();
                self.stop_audition();
                self.clear_stage();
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
        let switcher = ui.add_enabled_ui(onboarding::allows(step, Step::Preview), |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.show_original_gear, false, "OSK preview");
                ui.selectable_value(&mut self.show_original_gear, true, "DJMAX preview");
            });
        }).response.rect;
        ui.add_enabled_ui(step.is_none(), |ui| {
            if self.show_original_gear {
                self.stop_practice();
                self.clear_stage();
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
                .fixed_decimals(1).speed(0.1).prefix("DJMAX speed "));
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
            ui.label(if self.requested_note.is_some() { "Loading note artwork…" } else { "Load the DJMAX skin library." });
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
            ui.heading("osu!mania export preview");
            if self.practice.is_some() {
                if ui.button("Stop").clicked() { self.stop_practice(); }
            } else {
                if ui.add_enabled(ready && self.textures.len() == self.keys, egui::Button::new("Practice")).clicked() {
                    self.start_practice();
                }
                if ui.add_enabled(ready, egui::Button::new("Test hit"))
                    .on_hover_text("Click a lane to test a hit. Shift-click for a lower judgement. Right-click for a miss.")
                    .clicked()
                {
                    self.preview_hit = Some(TrialHit::record(self.preview_hit, (self.keys - 1) / 2, 0));
                }
            }
            if waiting || self.stage.as_ref().is_some_and(StagePreview::loading) {
                ui.spinner().on_hover_text("Updating the OSK preview");
            } else if !ready && ui.button("Retry preview").clicked() {
                self.stage = None;
            }
        });
        ui.add(egui::Slider::new(&mut self.speed, 1.0..=40.0).text("Scroll speed").step_by(0.1))
            .on_hover_text("osu!lazer scroll speed for practice. Change the scroll speed in osu! after import.");
        if ui.add_enabled(cfg!(feature="audio"), egui::Checkbox::new(&mut self.sound_enabled, "Practice audio")).changed() {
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
                let position = state.chart.y_at(f64::from(measure), state.time, hit_position, self.speed);
                if (0.0..hit_position).contains(&position) {
                    let row = Rect::from_center_size(pos2(field.center().x, map_y(position)), vec2(field.width(), scale * 0.75));
                    lane_painter.rect_filled(row, 0.0, Color32::from_white_alpha(110));
                }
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
            if let Some(stage) = scene {
                let strength = export_preview::stage_light_strength(pressed, since_release);
                stage.paint_stage_light(&lane_painter, index, lane, scale, strength, upscroll);
                if stage.paint_key(&lane_painter, index, lane, scale, pressed, upscroll) { continue; }
            }
            let h = scale * 23.0;
            let y = if upscroll { lane.top() } else { lane.bottom() - h };
            let cap = Rect::from_min_size(pos2(lane.left(), y), vec2(lane.width(), h));
            lane_painter.rect_filled(cap, 2.0, if pressed { Color32::from_rgb(50, 126, 220) } else { Color32::from_gray(44) });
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
        if layout.client_notes { caption.push_str("  ·  osu! default notes"); }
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
        if self.file_dialog.is_none() {
            if let Some(Err(error)) = self.guide.keyboard(ctx) {
                self.status = format!("Could not save guide completion: {error}");
            }
        }
        egui::TopBottomPanel::top("header").show(ctx,|ui|{
            ui.horizontal(|ui| {
                ui.heading("Respect2Mania");
                ui.label(concat!("v", env!("CARGO_PKG_VERSION"), " · Rust dev"));
                let available = self.guide.step().is_none();
                let guide = ui.add_enabled(available, egui::Button::new("Getting started"));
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
                    ui.hyperlink_to("Manual", format!("{repo}/blob/dev/docs/rust-user-guide.md"));
                    ui.hyperlink_to("GitHub", repo);
                    ui.hyperlink_to("Report an issue", format!("{repo}/issues"));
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
            self.status = format!("Could not save guide completion: {error}");
        }
        self.finish_smoke(ctx);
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
