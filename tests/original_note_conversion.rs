use image::{Rgba,RgbaImage};
use respect2mania::{note_design::{Lane,NoteDesign,TrackDesign},original_notes::*,osk::{archive_bytes,original_note_skin}};
use std::{collections::BTreeMap,io::{Cursor,Read},sync::Arc};

fn solid(w:u32,h:u32,color:[u8;4])->RgbaImage{RgbaImage::from_pixel(w,h,Rgba(color))}
#[test]
fn hold_slices_ribbon_and_fallback(){
    let tap=solid(8,8,[1,2,3,255]);
    let sprite=solid(8,20,[9,8,7,255]);
    let [head,body,tail]=hold_parts(&sprite,&tap,[8.0,20.0],[0.0,4.0,0.0,3.0]).unwrap();
    assert_eq!(head.dimensions(),(8,4));assert_eq!(body.dimensions(),(8,13));assert_eq!(tail.dimensions(),(8,3));
    let [head,body,tail]=hold_parts(&sprite,&tap,[8.0,20.0],[0.0;4]).unwrap();
    assert_eq!(head,tap);assert_eq!(tail,tap);assert_eq!(body.dimensions(),(8,4));
    let round=solid(10,10,[255,255,255,255]);
    let [head,ribbon,tail]=hold_parts(&round,&tap,[10.0,10.0],[4.0,4.0,4.0,4.0]).unwrap();
    assert_eq!(head,round);assert_eq!(tail,round);assert_eq!(ribbon.dimensions(),(10,2));
    assert_eq!(ribbon.get_pixel(0,0)[3],0);assert_eq!(ribbon.get_pixel(5,0)[3],255);
    let mut cap=RgbaImage::new(8,4);cap.put_pixel(3,2,Rgba([255,255,255,255]));
    let aligned=align_hold_cap(&cap,&solid(8,2,[255,255,255,255]),0).unwrap();
    assert_eq!(aligned.dimensions(),(8,8));assert_eq!(aligned.get_pixel(3,6)[3],255);
}
#[test]
fn animation_resamples_preserves_all_original_frames(){
    let a=Arc::new(solid(8,8,[255,0,0,255]));let b=Arc::new(solid(8,8,[0,255,0,255]));
    assert!(note_sequence(&[a.clone(),a.clone()],&a,false).unwrap().is_empty());
    assert_eq!(note_sequence(&[b.clone(),b.clone()],&a,false).unwrap().len(),1);
    let sequence=note_sequence(&[a.clone(),b.clone()],&a,false).unwrap();
    assert_eq!(sequence.len(),59);assert_eq!(sequence.first().unwrap().as_ref(),a.as_ref());assert_eq!(sequence.last().unwrap().as_ref(),b.as_ref());
    assert_eq!(note_sequence(&[a.clone(),b.clone()],&a,true).unwrap().len(),33);
}
fn source_lane(mode:usize,index:usize)->Arc<Lane>{
    let image=Arc::new(solid(8,8,[mode as u8,index as u8,0,255]));
    Arc::new(Lane{parts:std::array::from_fn(|_|image.clone()),animations:std::array::from_fn(|i|if i==0{vec![image.clone(),image.clone()]}else{vec![]})})
}
#[test]
fn original_lane_mapping_transform_and_osk(){
    let mut sources=BTreeMap::new();
    for mode in [4,5,6,8]{sources.insert(mode,(0..mode).map(|i|source_lane(mode,i)).collect());}
    let default=NoteDesign::default();
    let prepared=prepare_original_notes(&sources,&[1,4,8,9,10],&default,false).unwrap();
    assert!(Arc::ptr_eq(&prepared[&1][0],&sources[&5][2]));
    assert!(Arc::ptr_eq(&prepared[&8][0],&sources[&6][1]));
    assert!(Arc::ptr_eq(&prepared[&9][4],&sources[&5][2]));
    assert!(Arc::ptr_eq(&prepare_original_notes(&sources,&[8],&default,true).unwrap()[&8][0],&sources[&8][0]));
    let mut design=NoteDesign{scale:50,..default};
    design.tracks.insert(1,vec![TrackDesign{note_colour:Some([255,20,90]),track_colour:Some([30,35,70]),..Default::default()}]);
    let skin=original_note_skin(&sources,&[1,4,8],&design,true,false).unwrap();
    assert_eq!(skin.rows.len(),3);
    assert!(skin.images["note-1k-0.png"].width()==16);
    assert_eq!(skin.images["note-1k-0.png"].get_pixel(0,0)[3],0);
    assert_eq!(skin.images["note-1k-0-1.png"],skin.images["note-1k-0.png"]);
    let mut archive=zip::ZipArchive::new(Cursor::new(archive_bytes(&skin,"Original notes","Test").unwrap())).unwrap();
    assert_eq!(archive.len(),skin.images.len()+1);
    let mut ini=String::new();archive.by_name("skin.ini").unwrap().read_to_string(&mut ini).unwrap();
    assert!(ini.contains("Colour1: 30,35,70,255"));assert_eq!(ini.matches("UpsideDown: 1").count(),3);
    assert!(prepare_original_notes(&BTreeMap::new(),&[4],&design,false).is_err());
}
