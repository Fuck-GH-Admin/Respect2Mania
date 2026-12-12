use image::{Rgba,RgbaImage};
use respect2mania::{decoration::{BakedSlot,Decorations,PackedFrame,Slot},gear::{Gear,KeyArt,KeyPair,KeyPose},scene_render::Bounds,osk::{custom_skin,archive_bytes},stage_layout};
use std::{sync::Arc,io::{Cursor,Read}};
fn image(w:u32,h:u32,c:[u8;4])->Arc<RgbaImage>{Arc::new(RgbaImage::from_pixel(w,h,Rgba(c)))}
fn seq(slot:Slot,w:u32,h:u32,overlap:u32,animated:bool)->BakedSlot{
    let a=Arc::new(PackedFrame::encode(&image(w,h,[255,0,0,255])).unwrap());
    let b=Arc::new(PackedFrame::encode(&image(w,h,[0,255,0,255])).unwrap());
    BakedSlot{slot,bounds:slot.viewport(),frames:if animated{vec![a,b]}else{vec![a]},fps:if animated{20.0}else{60.0},overlap,pixel_ratio:2}
}
fn gear()->Gear{
    let mut gear=Gear::default();
    for mode in [4,5,6]{
        gear.keys.insert(mode,(0..mode).map(|_|KeyPair{idle:Some(KeyArt{image:image(3,3,[255,255,255,255]),pose:Some(KeyPose{width:80.,height:40.,center_x:0.,center_y:-350.})}),..Default::default()}).collect());
    }
    gear.line=Some(image(100,2,[255;4]));gear
}
#[test]
fn foreground_loop_side_overlap_and_key_backdrop(){
    let decos=Decorations::from([(Slot::Left,seq(Slot::Left,30,40,12,true)),(Slot::Bottom,seq(Slot::Bottom,32,20,0,false))]);
    let mut skin=custom_skin(&[4],&Default::default(),false).unwrap();
    stage_layout::apply(&mut skin,&gear(),&decos,false,true,true,false).unwrap();
    assert!(skin.encoded_images.contains_key("mania-stage-bottom-0@2x.png"));
    assert!(skin.encoded_images.contains_key("respect2mania/left/000.png"));
    assert!(skin.images.contains_key("gear-4k-key0.png"));
    let mut zip=zip::ZipArchive::new(Cursor::new(archive_bytes(&skin,"Stage","Test").unwrap())).unwrap();
    let mut ini=String::new();zip.by_name("skin.ini").unwrap().read_to_string(&mut ini).unwrap();
    assert!(ini.contains("StageBottom: mania-stage-bottom"));assert!(ini.contains("StageHint: mania-stage-hint"));assert!(ini.contains("StageLeft: mania-stage-left"));
}

#[test]
fn live_preview_uses_the_exported_frame_at_the_same_timestamp() {
    let decorations = Decorations::from([
        (Slot::Left, seq(Slot::Left, 30, 40, 12, true)),
        (Slot::Bottom, seq(Slot::Bottom, 32, 20, 0, true)),
    ]);
    let gear = gear();
    for (mode, upscroll, animate_sides) in [(4, false, true), (3, true, false)] {
        let mut export = custom_skin(&[mode], &Default::default(), upscroll).unwrap();
        let mut preview = export.clone();
        stage_layout::apply(&mut export, &gear, &decorations, false, true, animate_sides, upscroll).unwrap();
        let (_, animation) = stage_layout::apply_for_preview(
            &mut preview, Some(&gear), &decorations, false, true, animate_sides, upscroll, true,
        ).unwrap();
        assert_eq!(export.rows, preview.rows);
        let (initial, density) = preview.preview_image("mania-stage-bottom").unwrap().unwrap();
        assert_eq!(density, 2);
        let mut renderer = animation.unwrap();
        let mut current = initial.as_ref().clone();
        for frame in 0..12 {
            let milliseconds = (f64::from(frame) + 0.5) * 1000.0 / 60.0;
            let expected = format!("mania-stage-bottom-{}", frame % 6);
            let (pixels, _) = export.preview_image(&expected).unwrap().unwrap();
            if let Some(new) = renderer.frame_at(milliseconds).unwrap() { current = new; }
            assert_eq!(&current, pixels.as_ref(), "{mode}K frame {frame}");
        }
    }
}
#[test]
fn narrow_static_sides_and_upscroll_footer(){
    let mut bottom=seq(Slot::Bottom,16,10,0,false);bottom.bounds=Bounds{left:-260.,right:260.,bottom:-560.,top:-345.};
    let decos=Decorations::from([(Slot::Right,seq(Slot::Right,16,40,0,false)),(Slot::Bottom,bottom)]);
    let mut skin=custom_skin(&[1,4],&Default::default(),true).unwrap();
    stage_layout::apply(&mut skin,&gear(),&decos,false,true,false,true).unwrap();
    assert!(skin.encoded_images.contains_key("mania-stage-right-44w.png"));
    assert!(skin.encoded_images.contains_key("mania-stage-bottom@2x.png"));
    assert!(skin.rows[0].1.iter().any(|(k,v)|k=="UpsideDown"&&v=="1"));
}


#[test]
fn native_health_geometry_and_hud_fallback(){
    use respect2mania::gear::{self,Affine,HealthPlacement};
    let fill=image(120,4,[255,30,20,255]);
    let placement=HealthPlacement::from_sprite(&fill,[0.5,0.5],4.,Affine([0.,-1.,1.,0.,-260.,-200.])).unwrap().unwrap();
    assert_eq!(placement.slots,vec![Slot::Left]);assert_eq!(placement.direction,1);assert_eq!(placement.length,120.);
    let mut gear=gear();gear.health=Some(fill);gear.health_placement=Some(placement);
    let mut skin=custom_skin(&[4],&Default::default(),false).unwrap();
    let empty=Decorations::new();
    assert!(!gear::add_native_health(&mut skin,&gear,&empty,480./1080.,-540.,false).unwrap());
    let decos=Decorations::from([(Slot::Left,seq(Slot::Left,16,40,0,false))]);
    stage_layout::apply(&mut skin,&gear,&decos,false,true,false,false).unwrap();
    let hud=std::str::from_utf8(&skin.extra["MainHUDComponents.json"]).unwrap();
    assert!(hud.contains("LegacyHealthDisplay"));assert!(hud.contains("\"Rotation\":-90"));
    assert!(hud.contains("LegacyScoreCounter"));assert_eq!(skin.images["scorebar-colour@2x.png"].dimensions(),(106,4));
    let mut compact=custom_skin(&[4],&Default::default(),false).unwrap();
    stage_layout::apply_with_health(&mut compact,&gear,&decos,false,true,false,false,false).unwrap();
    assert!(!compact.extra.contains_key("MainHUDComponents.json"));
    assert_eq!(compact.images["scorebar-colour@2x.png"].width(),176);
}


#[test]
fn independently_selected_decoration_without_base_gear(){
    let decos=Decorations::from([(Slot::Right,seq(Slot::Right,16,40,0,false)),(Slot::Bottom,seq(Slot::Bottom,16,10,0,false))]);
    let mut skin=custom_skin(&[1,4],&Default::default(),false).unwrap();
    stage_layout::apply_optional_gear(&mut skin,None,&decos,false,false,false,false,true).unwrap();
    assert!(skin.encoded_images.contains_key("mania-stage-right-44w.png"));
    assert!(skin.rows[0].1.iter().any(|(k,v)|k=="HitPosition"&&v=="335"));
    assert!(!skin.images.keys().any(|n|n.starts_with("gear-")));
    assert!(!skin.extra.contains_key("MainHUDComponents.json"));
    assert!(skin.images.contains_key("mania-stage-light-clear.png"));
}

#[test]
fn stable_health_clears_the_right_decoration_and_retains_fill_length() {
    let decos = Decorations::from([(Slot::Right, seq(Slot::Right, 90, 40, 0, false))]);
    let mut gear = gear();
    gear.health = Some(image(160, 4, [255, 60, 90, 255]));
    let mut skin = custom_skin(&[4], &Default::default(), false).unwrap();
    stage_layout::apply_with_health(&mut skin, &gear, &decos, false, true, false, false, false).unwrap();
    let colour = &skin.images["scorebar-colour@2x.png"];
    let bg = &skin.images["scorebar-bg@2x.png"];
    let alpha = respect2mania::decoration::alpha_bounds(colour).unwrap();
    assert!(alpha[1] > 0);
    assert_eq!(alpha[2] - alpha[0], 176);
    let frame = respect2mania::decoration::alpha_bounds(bg).unwrap();
    assert_eq!(frame, [alpha[0] + 10, alpha[1] + 32, alpha[2] + 10, alpha[3] + 32]);
    assert!(!skin.extra.contains_key("MainHUDComponents.json"));
}
