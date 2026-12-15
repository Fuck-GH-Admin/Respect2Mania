use respect2mania::gear::{apply_gear, Gear, KeyPair};
use respect2mania::layout::{automatic_skin_name,column_widths,skin_filename,source_lanes};
use respect2mania::note_design::{custom_note_parts,transform_lane,NoteDesign,Shape,TrackDesign};
use respect2mania::osk::{archive_bytes,custom_skin,default_note_skin,write_skin,write_skin_file,Skin};
use std::io::{Cursor,Read};
use std::sync::Arc;
use image::{Rgba,RgbaImage};
use zip::ZipArchive;

#[test]
fn all_layouts_and_names(){
    for mode in 1..=10{assert_eq!(column_widths(mode).unwrap().len(),mode);assert_eq!(source_lanes(mode,false).unwrap().len(),mode);}
    assert_eq!(source_lanes(8,true).unwrap(),(0..8).map(|i|(8,i)).collect::<Vec<_>>());
    assert_eq!(source_lanes(9,false).unwrap()[4],(5,2));
    assert!(column_widths(0).is_none());assert!(source_lanes(11,false).is_none());
    let name=automatic_skin_name(Some("GearVex2"),Some("NoteCustom"),Some("JudgementPixelArt"),Some("ComboDefault"));
    assert_eq!(name,"EXTENSION 2 + 自定义音符 + PixelArt + RESPECT");
    assert_eq!(skin_filename("CON"),"_CON.osk");assert_eq!(skin_filename("A/B: C"),"A_B_ C.osk");
}
#[test]
fn rgba_and_animation_tint_scale(){
    let white=Arc::new(RgbaImage::from_pixel(12,12,Rgba([255,255,255,255])));
    let mut lane=custom_note_parts(Shape::Ball,[255,255,255],100).unwrap();
    lane.parts[0]=white.clone();lane.animations[0]=vec![white.clone(),white.clone()];
    let changed=transform_lane(&lane,Some([255,20,90]),50).unwrap();
    assert_eq!(changed.parts[0].dimensions(),(24,12));
    assert_eq!(changed.parts[0].get_pixel(12,0).0,[255,20,90,255]);
    assert_eq!(changed.parts[0].get_pixel(0,0)[3],0);
    assert_eq!(changed.animations[0][1],changed.parts[0]);
    assert_eq!(lane.parts[0].get_pixel(0,0).0,[255,255,255,255]);
    assert!(transform_lane(&lane,None,0).is_err());
}
#[test]
fn custom_1_to_10k_zip_png_and_configuration(){
    let mut design=NoteDesign{ball_colour:[245,64,64],brick_colour:[35,224,107],..NoteDesign::default()};
    design.tracks.insert(3,vec![TrackDesign{track_colour:Some([30,35,70]),..Default::default()},
        TrackDesign{shape:Some(Shape::Brick),..Default::default()},
        TrackDesign{shape:Some(Shape::Ball),note_colour:Some([77,170,255]),track_colour:None}]);
    let skin=custom_skin(&(1..=10).collect::<Vec<_>>(),&design,true).unwrap();
    assert_eq!(skin.images.len(),12); // three unique lane palettes across all modes
    let bytes=archive_bytes(&skin,"Test\nName","DJMAX RESPECT V").unwrap();
    let mut archive=ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(archive.len(),13);
    let mut ini=Vec::new();archive.by_name("skin.ini").unwrap().read_to_end(&mut ini).unwrap();
    assert_eq!(&ini[..3],&[0xef,0xbb,0xbf]);
    let ini=std::str::from_utf8(&ini[3..]).unwrap();
    assert!(ini.contains("Name: Test Name\r\n"));assert!(ini.contains("Colour1: 30,35,70,255\r\n"));
    assert_eq!(ini.matches("[Mania]").count(),10);assert_eq!(ini.matches("UpsideDown: 1").count(),10);
    let ten_keys = ini.split("[Mania]\r\n").find(|row| row.starts_with("Keys: 10\r\n")).unwrap();
    assert!(ten_keys.lines().any(|line| line == "SplitStages: 0"));
    assert_eq!(ini.matches("SplitStages:").count(), 1);
    for (filename,img) in &skin.images{
        let mut png=Vec::new();archive.by_name(filename).unwrap().read_to_end(&mut png).unwrap();
        assert_eq!(image::load_from_memory_with_format(&png,image::ImageFormat::Png).unwrap().to_rgba8(),**img);
    }
    let ball=custom_note_parts(Shape::Ball,design.ball_colour,100).unwrap();
    let brick=custom_note_parts(Shape::Brick,design.brick_colour,100).unwrap();
    assert!(ball.parts[0].height()>brick.parts[0].height());
    assert_eq!(&ball.parts[0].get_pixel(49,54).0[..3],&design.ball_colour);
    assert_eq!(&brick.parts[0].get_pixel(49,14).0[..3],&design.brick_colour);
    assert_eq!(ball.parts[2].height(),1);
}
#[test]
fn archives_sound_without_images() {
    let mut skin = default_note_skin(&[4], &NoteDesign::default(), false).unwrap();
    assert!(archive_bytes(&skin, "Sound Only", "Test").is_err());

    let sound_path = "respect2mania/sounds/fever_start.ogg";
    let sample = b"OggS\0\x01\x02\xff";
    skin.extra.insert(sound_path.to_owned(), sample.to_vec());
    let bytes = archive_bytes(&skin, "Sound Only", "Test").unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(archive.len(), 2);
    let mut sound = Vec::new();
    archive.by_name(sound_path).unwrap().read_to_end(&mut sound).unwrap();
    assert_eq!(sound, sample);
}

#[test]
fn stable_import_warning_counts_each_archived_png() {
    let mut skin = Skin::default();
    let encoded = Arc::new(Vec::new());
    skin.encoded_images.extend((0..28_799).map(|frame| (format!("stage-{frame}.png"), encoded.clone())));
    assert!(!skin.may_require_stable_restart());

    skin.images.insert("note.png".into(), Arc::new(RgbaImage::new(1, 1)));
    assert!(skin.may_require_stable_restart());
}

#[test]
fn client_notes_keep_each_modes_track_colours_when_gear_is_added() {
    let mut design = NoteDesign::default();
    let mut four_keys = vec![TrackDesign::default(); 4];
    four_keys[1].track_colour = Some([40, 125, 187]);
    four_keys[1].note_colour = Some([3, 22, 101]);
    design.tracks.insert(4, four_keys);
    let mut six_keys = vec![TrackDesign::default(); 6];
    six_keys[5].track_colour = Some([171, 36, 81]);
    design.tracks.insert(6, six_keys);

    let mut skin = default_note_skin(&[4, 6], &design, false).unwrap();
    let gear = Gear {
        keys: [(4, vec![KeyPair::default(); 4]), (6, vec![KeyPair::default(); 6])].into(),
        ..Gear::default()
    };
    apply_gear(&mut skin, &gear, false, false).unwrap();
    let bytes = archive_bytes(&skin, "Client notes", "Test").unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut ini = String::new();
    archive.by_name("skin.ini").unwrap().read_to_string(&mut ini).unwrap();
    let sections: Vec<_> = ini.split("[Mania]").skip(1).collect();
    assert!(sections[0].contains("Colour2: 40,125,187,255\r\n"));
    assert!(sections[1].contains("Colour6: 171,36,81,255\r\n"));
    assert!(!sections[1].contains("40,125,187"));
    assert!(!ini.contains("NoteImage") && !ini.contains("3,22,101"));
}

#[test]
fn rejects_duplicate_paths_and_preserves_existing_output(){
    let mut skin=custom_skin(&[4],&NoteDesign::default(),false).unwrap();
    skin.extra.insert("../escape".to_owned(),vec![1]);
    assert!(archive_bytes(&skin,"Test","Test").is_err());skin.extra.clear();
    skin.extra.insert("SKIN.INI".to_owned(),vec![1]);assert!(archive_bytes(&skin,"Test","Test").is_err());skin.extra.clear();
    let path=std::env::temp_dir().join(format!("respect2mania-osk-{}.osk",std::process::id()));
    std::fs::OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
    assert!(write_skin(&skin,&path,"Test","Test").is_err());assert_eq!(std::fs::metadata(&path).unwrap().len(),0);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(write_skin(&skin,&path,"Test","Test").unwrap(),path);
    assert!(std::fs::metadata(&path).unwrap().len()>0);
    std::fs::remove_file(&path).unwrap();

    std::fs::create_dir(&path).unwrap();
    assert!(write_skin_file(&skin, &path, "Test", "Test").is_err());
    assert!(path.read_dir().unwrap().next().is_none());
    let from_folder = write_skin(&skin, &path, "Test", "Test").unwrap();
    assert_eq!(from_folder, path.join("Test.osk"));
    std::fs::remove_file(from_folder).unwrap();
    std::fs::remove_dir(&path).unwrap();
}
