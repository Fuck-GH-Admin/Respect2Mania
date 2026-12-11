//! Native GUI development workbench. The game asset extraction backend is not yet connected.
use eframe::egui::{self, Color32, ColorImage, FontId, Key, Rect, TextureHandle, Vec2, pos2, vec2};
use respect2mania::{
    catalog::{self, Catalog}, layout::column_widths, note_design::{self, NoteDesign, Shape, TrackDesign},
    osk::{custom_skin, write_skin}, practice::{self, PracticeState}, steam,
};
use std::{path::{Path, PathBuf}, sync::mpsc, time::{Duration, Instant}};

type LoadResult = Result<(PathBuf, Catalog), String>;
struct LaneTextures {
    parts: [TextureHandle;4],
    track_colour: [u8;3],
}
struct Workbench {
    game: String,
    catalog: Option<Catalog>,
    loading: Option<mpsc::Receiver<LoadResult>>,
    search: String,
    category: &'static str,
    selected_asset: Option<String>,
    design: NoteDesign,
    modes: [bool;10],
    keys: usize,
    upscroll: bool,
    name: String,
    output: String,
    status: String,
    preview_key: Option<(usize, NoteDesign)>,
    textures: Vec<LaneTextures>,
    speed: f64,
    practice: Option<(Instant, PracticeState)>,
    smoke: Option<PathBuf>,
    smoke_frames: usize,
}
impl Workbench {
    fn new(cc: &eframe::CreationContext<'_>, smoke: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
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
        Self {
            game: String::new(), catalog: None, loading: None, search: String::new(),
            category: "note", selected_asset: None, design: NoteDesign::default(),
            modes: std::array::from_fn(|i| matches!(i+1,4|5|6|8)), keys: 4, upscroll: false,
            name: "Respect2Mania Custom".into(), output: String::new(),
            status: "Rust development build — original assets are not yet connected.".into(),
            preview_key: None, textures: Vec::new(), speed: practice::DEFAULT_SPEED,
            practice: None, smoke, smoke_frames: 0,
        }
    }
    fn start_load(&mut self, automatic: bool) {
        if self.loading.is_some() { return; }
        let path = self.game.trim().to_owned();
        let (send, recv) = mpsc::channel();
        self.loading = Some(recv);
        self.status = "Reading local catalog…".into();
        std::thread::spawn(move || {
            let result = (|| {
                let install = if automatic {
                    steam::find_installation().ok_or("Steam installation not found".to_owned())?
                } else {
                    if path.is_empty() { return Err("Enter a game or Steam directory.".into()); }
                    steam::manual_installation(Path::new(&path)).map_err(|e|e.to_string())?
                };
                let catalog = catalog::load_catalog(&install.aa).map_err(|e|e.to_string())?;
                Ok((install.game_directory().to_owned(), catalog))
            })();
            let _ = send.send(result);
        });
    }
    fn poll_load(&mut self, ctx: &egui::Context) {
        let Some(receiver) = &self.loading else { return };
        match receiver.try_recv() {
            Ok(Ok((path, catalog))) => {
                self.game = path.to_string_lossy().into_owned();
                self.catalog = Some(catalog);
                self.selected_asset = None;
                self.status = "Catalog loaded. Original skins are browse-only in this build.".into();
                self.loading = None;
            }
            Ok(Err(error)) => { self.status = error; self.loading = None; }
            Err(mpsc::TryRecvError::Disconnected) => { self.status = "Catalog worker stopped.".into(); self.loading = None; }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
        }
    }
    fn refresh_textures(&mut self, ctx: &egui::Context) {
        if self.preview_key.as_ref().is_some_and(|(mode, design)| *mode == self.keys && design == &self.design) { return; }
        let tracks = self.design.for_mode(self.keys).expect("validated UI state");
        let mut result = Vec::new();
        for (index, track) in tracks.into_iter().enumerate() {
            let shape = track.shape.unwrap_or(self.design.shape);
            let colour = track.note_colour.unwrap_or_else(||self.design.colour(shape));
            let lane = match note_design::custom_note_parts(shape,colour,self.design.scale) {
                Ok(lane) => lane, Err(e) => { self.status = e.to_string(); return; }
            };
            let parts = std::array::from_fn(|i| {
                let img = &lane.parts[i];
                let data = ColorImage::from_rgba_unmultiplied([img.width() as usize,img.height() as usize],img.as_raw());
                ctx.load_texture(format!("lane-{index}-{i}"),data,egui::TextureOptions::LINEAR)
            });
            result.push(LaneTextures { parts, track_colour: track.track_colour.unwrap_or([25,28,36]) });
        }
        self.textures = result;
        self.preview_key = Some((self.keys, self.design.clone()));
    }
    fn output_path(&self) -> Result<&Path,String> {
        let path = self.output.trim();
        if path.is_empty() { Err("Enter an output directory or file path.".into()) } else { Ok(Path::new(path)) }
    }
    fn export(&mut self, chart: bool) {
        let result = (|| -> Result<PathBuf,String> {
            let path = self.output_path()?;
            if chart {
                let path = if path.is_dir() { path.join(format!("Respect2Mania {}K.osz",self.keys)) } else { path.with_extension("osz") };
                practice::write_practice_chart(&practice::practice_chart(self.keys).map_err(|e|e.to_string())?,&path).map_err(|e|e.to_string())
            } else {
                let modes: Vec<_> = self.modes.iter().enumerate().filter_map(|(i,on)|on.then_some(i+1)).collect();
                let skin = custom_skin(&modes,&self.design,self.upscroll).map_err(|e|e.to_string())?;
                write_skin(&skin,path,&self.name,"Respect2Mania").map_err(|e|e.to_string())
            }
        })();
        self.status = match result { Ok(path)=>format!("Saved {}",path.display()),Err(e)=>format!("Export failed: {e}") };
    }
    fn left(&mut self,ui:&mut egui::Ui) {
        ui.heading("Local skin library");
        ui.label("DJMAX / aa / Steam directory");
        ui.text_edit_singleline(&mut self.game);
        ui.horizontal(|ui|{
            if ui.add_enabled(self.loading.is_none(),egui::Button::new("Auto detect")).clicked(){self.start_load(true);}
            if ui.add_enabled(self.loading.is_none(),egui::Button::new("Load path")).clicked(){self.start_load(false);}
        });
        if self.loading.is_some(){ui.spinner();}
        ui.separator();
        for (key,label) in [("note","Notes"),("gear","Gear"),("judgement","Judgement"),("coolbomb","Coolbomb"),("combo","Combo")] {
            if ui.selectable_label(self.category==key,label).clicked(){self.category=key;self.selected_asset=None;}
        }
        ui.text_edit_singleline(&mut self.search);
        ui.small("Search names. Original assets are browse-only.");
        if let Some(catalog)=&self.catalog {
            let search=self.search.to_lowercase();
            egui::ScrollArea::vertical().show(ui,|ui|{
                for item in &catalog[self.category]{
                    let visible=respect2mania::layout::component_name(item.category,&item.name);
                    if !visible.to_lowercase().contains(&search)&&!item.name.to_lowercase().contains(&search){continue;}
                    if ui.selectable_label(self.selected_asset.as_ref()==Some(&item.name),visible).clicked(){self.selected_asset=Some(item.name.clone());}
                    if self.selected_asset.as_ref()==Some(&item.name){
                        ui.small(format!("{} bundles | {}",item.bundles.len(),item.resource_type));
                    }
                }
            });
        } else { ui.small("Load your local game to browse its catalog."); }
    }
    fn right(&mut self,ui:&mut egui::Ui) {
        ui.heading("Custom note export");
        ui.horizontal(|ui|{
            ui.selectable_value(&mut self.design.shape,Shape::Ball,"Ball");
            ui.selectable_value(&mut self.design.shape,Shape::Brick,"Brick");
        });
        ui.horizontal(|ui|{ui.label("Ball");ui.color_edit_button_srgb(&mut self.design.ball_colour);});
        ui.horizontal(|ui|{ui.label("Brick");ui.color_edit_button_srgb(&mut self.design.brick_colour);});
        ui.add(egui::Slider::new(&mut self.design.scale,50..=100).text("Size %"));
        ui.checkbox(&mut self.upscroll,"Upscroll");
        ui.separator();
        ui.label("Preview / practice keys");
        let old=self.keys;
        ui.add(egui::Slider::new(&mut self.keys,1..=10));
        if old!=self.keys{self.practice=None;}
        let mut tracks=self.design.for_mode(self.keys).expect("valid mode");
        let original=tracks.clone();
        egui::CollapsingHeader::new("Per-lane palette").show(ui,|ui|{
            for (i,track) in tracks.iter_mut().enumerate(){
                ui.label(format!("Lane {}",i+1));
                ui.horizontal(|ui|{
                    ui.selectable_value(&mut track.shape,None,"Default");
                    ui.selectable_value(&mut track.shape,Some(Shape::Ball),"Ball");
                    ui.selectable_value(&mut track.shape,Some(Shape::Brick),"Brick");
                });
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
        ui.label("Export modes");
        for group in 0..2 {
            ui.horizontal(|ui|{
                for i in group*5..group*5+5 { ui.checkbox(&mut self.modes[i],format!("{}K",i+1)); }
            });
        }
        ui.label("Skin name");ui.text_edit_singleline(&mut self.name);
        ui.label("Output path / directory");ui.text_edit_singleline(&mut self.output);
        if ui.button("Export custom .osk").clicked(){self.export(false);}
        if ui.button("Export practice .osz").clicked(){self.export(true);}
        ui.small("Only custom notes are exported. Game assets are not yet connected.");
    }
    fn input(&mut self,ctx:&egui::Context) {
        let Some((start,state))=&mut self.practice else{return};
        if ctx.wants_keyboard_input()||!ctx.input(|i|i.focused){self.practice=None;return;}
        let time=start.elapsed().as_secs_f64()*1000.0;
        let labels=practice::key_labels(self.keys).expect("valid key mode");
        for event in ctx.input(|i|i.events.clone()){
            if let egui::Event::Key{key,pressed,repeat,..}=event{
                if repeat{continue;}
                if let Some(lane)=labels.iter().position(|label|label_key(label)==Some(key)){
                    if pressed{state.press(lane,time);}else{state.release(lane,time);}
                }
            }
        }
        state.advance(time);
        if time>f64::from(state.chart.duration)+500.0{self.practice=None;}
        else{ctx.request_repaint_after(Duration::from_millis(8));}
    }
    fn preview(&mut self,ui:&mut egui::Ui) {
        ui.horizontal(|ui|{
            ui.heading("Custom skin preview");
            if self.practice.is_some(){
                if ui.button("Stop").clicked(){self.practice=None;}
            }else if ui.button("Practice").clicked(){
                self.practice=Some((Instant::now(),PracticeState::new(practice::practice_chart(self.keys).expect("valid keys"))));
            }
        });
        ui.add(egui::Slider::new(&mut self.speed,1.0..=40.0).text("Scroll speed").step_by(0.1));
        ui.small("Silent practice (audio output pending). Use the listed keys.");
        let labels=practice::key_labels(self.keys).unwrap();
        let widths=column_widths(self.keys).unwrap();
        let width_sum=widths.iter().sum::<u32>() as f32;
        let size=vec2(ui.available_width().max(160.0),ui.available_height().max(250.0));
        let (rect,_) = ui.allocate_exact_size(size,egui::Sense::hover());
        let painter=ui.painter_at(rect);
        painter.rect_filled(rect,4.0,Color32::from_rgb(14,16,22));
        let height=(rect.height()-24.0).max(100.0);
        let field_width=(width_sum*height/480.0).min(rect.width()-16.0);
        let left=rect.center().x-field_width/2.0;
        let top=rect.top()+12.0;
        let scale=height/480.0;
        let map_y=|y:f64|top+if self.upscroll {(480.0-y as f32)*scale}else{y as f32*scale};
        let hit=map_y(405.0);
        let mut lanes=Vec::new();let mut x=left;
        for (index,w) in widths.iter().enumerate(){
            let w=*w as f32/width_sum*field_width;
            let lane=Rect::from_min_size(pos2(x,top),vec2(w,height));
            let rgb=self.textures.get(index).map(|t|t.track_colour).unwrap_or([25,28,36]);
            painter.rect_filled(lane,0.0,Color32::from_rgb(rgb[0],rgb[1],rgb[2]));
            painter.line_segment([lane.left_top(),lane.left_bottom()],egui::Stroke::new(1.0,Color32::from_gray(88)));
            let pressed=self.practice.as_ref().is_some_and(|(_,s)|s.pressed.contains(&index));
            let cap_y=if self.upscroll {top}else{top+height-38.0};
            let cap=Rect::from_min_size(pos2(x,cap_y),vec2(w,38.0));
            painter.rect_filled(cap,2.0,if pressed{Color32::from_rgb(50,126,220)}else{Color32::from_gray(44)});
            painter.text(cap.center(),egui::Align2::CENTER_CENTER,labels[index],FontId::proportional(13.0),Color32::WHITE);
            lanes.push(lane);x+=w;
        }
        painter.line_segment([pos2(left,hit),pos2(left+field_width,hit)],egui::Stroke::new(2.0,Color32::LIGHT_BLUE));
        let uv=Rect::from_min_max(pos2(0.0,0.0),pos2(1.0,1.0));
        let paint_texture=|lane:Rect,texture:&TextureHandle,y:f32|{
            let w=lane.width();
            let size=texture.size_vec2();let h=w*size.y/size.x;
            painter.image(texture.id(),Rect::from_center_size(pos2(lane.center().x,y),vec2(w,h)),uv,Color32::WHITE);
        };
        if let Some((_,state))=&self.practice{
            for item in &state.notes{
                if item.completion.is_some(){continue;}
                let note=item.note;
                let lane=lanes[note.lane];let tex=&self.textures[note.lane];
                let head=if item.pinned(){hit}else{map_y(state.chart.y_at(f64::from(note.start),state.time,405.0,self.speed))};
                if let Some(end)=note.end{
                    let tail=map_y(state.chart.y_at(f64::from(end),state.time,405.0,self.speed));
                    let min=head.min(tail);let max=head.max(tail);
                    let body=Rect::from_min_max(pos2(lane.left(),min),pos2(lane.right(),max));
                    if body.intersects(rect){painter.image(tex.parts[2].id(),body,uv,Color32::WHITE);}
                    paint_texture(lane,&tex.parts[3],tail);paint_texture(lane,&tex.parts[1],head);
                }else{paint_texture(lane,&tex.parts[0],head);}
            }
            painter.text(pos2(rect.left()+10.0,rect.top()+10.0),egui::Align2::LEFT_TOP,
                format!("Combo {} | HP {:.0}% | {}",state.combo,state.health*100.0,state.last_hit.map_or("-",|h|practice::RESULT_ASSETS[h.result])),
                FontId::proportional(15.0),Color32::WHITE);
        }else{
            for (i,lane) in lanes.iter().enumerate(){
                if let Some(tex)=self.textures.get(i){paint_texture(*lane,&tex.parts[0],map_y(150.0+20.0*i as f64));}
            }
        }
    }
    fn finish_smoke(&mut self,ctx:&egui::Context) {
        if self.smoke.is_none(){return;}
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
            std::fs::write(&report,"pass: native window, three update frames, preview textures, custom OSK and practice OSZ\n")?;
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
        self.poll_load(ctx);
        egui::TopBottomPanel::top("header").show(ctx,|ui|{
            ui.heading("Respect2Mania | Rust dev");
            ui.small("Native development workbench — custom notes only; original game conversion pending.");
        });
        egui::TopBottomPanel::bottom("status").show(ctx,|ui|{ui.label(&self.status);});
        egui::SidePanel::left("library").default_width(250.0).show(ctx,|ui|self.left(ui));
        egui::SidePanel::right("export").default_width(320.0).show(ctx,|ui|egui::ScrollArea::vertical().show(ui,|ui|self.right(ui)));
        self.refresh_textures(ctx);
        self.input(ctx);
        egui::CentralPanel::default().show(ctx,|ui|self.preview(ui));
        self.finish_smoke(ctx);
    }
}
fn main()->eframe::Result{
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    if args.len()==1&&args[0]=="--version"{println!("Respect2Mania GUI v{} (Rust dev)",env!("CARGO_PKG_VERSION"));return Ok(());}
    let smoke=if args.len()==2&&args[0]=="--smoke"{Some(PathBuf::from(&args[1]))}
        else if args.is_empty(){None}else{eprintln!("Usage: respect2mania-gui [--smoke report.txt]");std::process::exit(2)};
    let options=eframe::NativeOptions{renderer:eframe::Renderer::Glow,
        viewport:egui::ViewportBuilder::default().with_inner_size(Vec2::new(1120.0,760.0)).with_min_inner_size(Vec2::new(900.0,540.0)),..Default::default()};
    eframe::run_native("Respect2Mania Rust dev",options,Box::new(move|cc|Ok(Box::new(Workbench::new(cc,smoke)))))
}
