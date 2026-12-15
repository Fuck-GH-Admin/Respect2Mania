use image::{Rgba,RgbaImage};
use respect2mania::{osk::{custom_skin,archive_bytes},skin_effects::*};
use std::{collections::BTreeMap,io::{Cursor,Read},sync::Arc};
fn img(w:u32,h:u32,color:[u8;4])->Arc<RgbaImage>{Arc::new(RgbaImage::from_pixel(w,h,Rgba(color)))}
#[test]
fn effect_padding_and_legacy_lighting(){
    let source=img(3,2,[255,0,0,128]);
    let effect=pad_effect(vec![Some(source.clone()),None,Some(img(5,4,[0,255,0,255]))],30.0).unwrap();
    assert_eq!(effect.frames[0].dimensions(),(5,4));
    assert_eq!(effect.frames[0].get_pixel(1,1).0,[255,0,0,128]);assert_eq!(effect.frames[0].get_pixel(0,0)[3],0);
    assert!(effect.frames[1].pixels().all(|p|p[3]==0));
    let mut skin=custom_skin(&[4],&Default::default(),false).unwrap();
    add_coolbomb(&mut skin,&effect).unwrap();
    assert_eq!(skin.images["lightingN-0@2x.png"].width(),144);assert_eq!(skin.images["lightingN-0.png"].width(),72);
    assert!(Arc::ptr_eq(&skin.images["lightingN-0.png"],&skin.images["lightingL-1.png"]));
    assert!(skin.images["lightingN-2.png"].pixels().all(|p|p[3]==0));
    disable_hit_explosions(&mut skin);
    assert!(!skin.images.contains_key("lightingN-0.png"));
    assert!(skin.images["lightingN.png"].pixels().all(|p|p[3]==0));
}
#[test]
fn static_judgments_and_font_baseline_archive(){
    let mut skin=custom_skin(&[4,8],&Default::default(),false).unwrap();
    let source=BTreeMap::from([("MAX".to_owned(),img(4,2,[255,0,0,255])),("BREAK".to_owned(),img(3,2,[0,0,255,255]))]);
    let missing=add_judgements(&mut skin,&source).unwrap();assert_eq!(missing.len(),4);
    let glyphs=('0'..='9').map(|c|(c,Glyph{image:img(4,4,[255,255,255,255]),x:if c=='0'{-1.0}else{0.0},top:4.0,width:4.0,height:4.0,advance:3.0})).collect();
    let (packed,overlap)=pack_combo_digits(&glyphs).unwrap();assert_eq!(overlap,20);assert_eq!(packed[&'1'].dimensions(),(50,40));
    add_combo(&mut skin,&glyphs).unwrap();
    let mut zip=zip::ZipArchive::new(Cursor::new(archive_bytes(&skin,"Test","Test").unwrap())).unwrap();
    assert!(zip.by_name("mania-hit300g.png").is_ok());assert!(zip.by_name("mania-hit0.png").is_ok());
    assert!(zip.by_name("combo-9.png").is_ok());
    let mut ini=String::new();zip.by_name("skin.ini").unwrap().read_to_string(&mut ini).unwrap();
    assert!(ini.contains("ComboPrefix: combo"));assert!(ini.contains("ComboOverlap: 20"));assert_eq!(ini.matches("ComboPosition: 140").count(),2);
}

#[test]
fn ranking_judgement_fits_results_without_resizing_gameplay_frames() {
    let mut skin = custom_skin(&[4, 10], &Default::default(), false).unwrap();
    let visible = RgbaImage::from_pixel(320, 40, Rgba([255, 180, 0, 255]));
    let mut source = RgbaImage::new(380, 80);
    image::imageops::replace(&mut source, &visible, 30, 20);
    let source = Arc::new(source);
    let animation = RgbaImage::from_pixel(320, 50, Rgba([255, 100, 0, 255]));
    add_judgements(&mut skin, &BTreeMap::from([("100".into(), source.clone())])).unwrap();
    add_judgement_animation(&mut skin, "300", vec![animation.clone()]);

    assert!(Arc::ptr_eq(&skin.images["judgement/mania-hit300.png"], &source));
    assert_eq!(*skin.images["judgement/mania-hit300-0.png"], animation);
    let summary = &skin.images["mania-hit300.png"];
    assert_eq!(summary.dimensions(), (192, 24));
    assert_eq!(*summary.get_pixel(0, 0), Rgba([255, 180, 0, 255]));
    assert!(!skin.images.contains_key("mania-hit300-0.png"));
    assert_eq!(skin.ini("Test", "Test").matches("Hit300: judgement/mania-hit300").count(), 2);
}
