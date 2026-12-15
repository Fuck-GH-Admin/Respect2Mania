use image::{Rgba,RgbaImage};
use respect2mania::{gear::*,note_design::{NoteDesign,TrackDesign},osk::{archive_bytes,custom_skin}};
use std::{collections::BTreeMap,io::{Cursor,Read},sync::Arc};
fn image(w:u32,h:u32,c:[u8;4])->Arc<RgbaImage>{Arc::new(RgbaImage::from_pixel(w,h,Rgba(c)))}
fn close(a:f64,b:f64){assert!((a-b).abs()<1e-8,"{a} != {b}");}
#[test]
fn unity_world_pose_and_pivot(){
    let parent=Affine::from_pose([10.0,20.0],[2.0,2.0],[0.0,0.0,0.0,1.0]).unwrap();
    let s=std::f64::consts::FRAC_1_SQRT_2;
    let child=Affine::from_pose([5.0,-3.0],[1.0,1.0],[0.0,0.0,s,s]).unwrap();
    let matrix=parent.compose(child);
    let center=matrix.point([0.0,0.0]);close(center[0],20.0);close(center[1],14.0);
    let pose=KeyPose::from_sprite(matrix,[8.0,4.0],[0.0,0.5]).unwrap();
    close(pose.width,8.0);close(pose.height,16.0);close(pose.center_x,20.0);close(pose.center_y,22.0);
}
#[test]
fn key_projection_and_health_rails(){
    let art=KeyArt{image:image(5,5,[255,0,0,255]),pose:Some(KeyPose{width:80.0,height:40.0,center_x:0.0,center_y:-330.0})};
    let key=project_key_cap(Some(&art),54,360,450,None).unwrap();
    assert_eq!(key.dimensions(),(86,192));assert!(key.pixels().any(|p|p[0]==255&&p[3]>0));
    assert!(project_key_cap(None,54,450,360,None).is_err());
    let mut health=RgbaImage::new(200,50);
    for y in [2,3,4,40,41]{for x in 10..190{health.put_pixel(x,y,Rgba([50,100,200,255]));}}
    assert_eq!(compact_health_strip(&health).unwrap().dimensions(),(180,3));
    let mut skin=custom_skin(&[4],&Default::default(),false).unwrap();
    add_health(&mut skin,&health).unwrap();
    assert_eq!(skin.images["scorebar-colour@2x.png"].dimensions(),(176,8));
    assert_eq!(skin.images["scorebar-bg@2x.png"].dimensions(),(196,48));
}

#[test]
fn four_key_slots_centre_both_states_without_changing_the_hit_position() {
    let mut gear = Gear::default();
    gear.keys.insert(4, [-140.0, -48.0, 48.0, 140.0].into_iter().map(|center_x| {
        let pose = KeyPose { width: 64.0, height: 22.0, center_x, center_y: -280.0 };
        let art = KeyArt { image: image(64, 22, [255, 0, 0, 255]), pose: Some(pose) };
        KeyPair { idle: Some(art.clone()), down: Some(art), beam: None }
    }).collect());
    let mut skin = custom_skin(&[4], &Default::default(), false).unwrap();
    assert!(skin.rows[0].1.contains(&("JudgementLine".into(), "1".into())));
    apply_gear(&mut skin, &gear, false, true).unwrap();
    assert!(skin.rows[0].1.contains(&("ColumnWidth".into(), "54,54,54,54".into())));
    assert!(skin.rows[0].1.contains(&("HitPosition".into(), "335".into())));
    assert!(skin.rows[0].1.contains(&("JudgementLine".into(), "0".into())));
    assert!(skin.rows[0].1.contains(&("StageHint".into(), "mania-stage-hint".into())));
    assert!(skin.images["mania-stage-hint.png"].pixels().all(|pixel| pixel[3] == 0));
    for index in 0..4 {
        for state in ["", "d"] {
            let cap = &skin.images[&format!("gear-4k-key{index}{state}.png")];
            let left = cap.enumerate_pixels().filter(|(_, _, pixel)| pixel[3] > 0).map(|(x, _, _)| x).min().unwrap();
            let right = cap.enumerate_pixels().filter(|(_, _, pixel)| pixel[3] > 0).map(|(x, _, _)| x + 1).max().unwrap();
            assert!((left + right).abs_diff(cap.width()) <= 1);
        }
    }
}
#[test]
fn beam_projection_chooses_neutral_and_retains_missing(){
    let red=KeyBeam{image:image(2,2,[255,0,0,255]),offset:4,colour:[255;4]};
    let neutral=KeyBeam{image:image(2,2,[255,255,255,255]),offset:8,colour:[200,190,180,0]};
    let stage=project_stage_light(&[Some(red),None,Some(neutral.clone())]).unwrap().unwrap();
    assert!(Arc::ptr_eq(&stage.image,&neutral.image));
    assert_eq!(stage.offset,6);assert_eq!(stage.colours,vec![[255,0,0,255],[0,0,0,1],[200,190,180,1]]);
}
#[test]
fn gear_archive_preserves_custom_colour_and_source_modes(){
    let mut design=NoteDesign::default();
    design.tracks.insert(1,vec![TrackDesign{track_colour:Some([2,3,4]),..Default::default()}]);
    let mut skin=custom_skin(&[1,4,8],&design,true).unwrap();
    let mut gear=Gear{line:Some(image(20,6,[0,255,0,255])),health:Some(image(120,4,[255,0,0,255])),colour:[100,150,200],..Default::default()};
    gear.keys=BTreeMap::from_iter([4,5,6,8].into_iter().map(|mode|(mode,(0..mode).map(|i|KeyPair{
        idle:Some(KeyArt{image:image(8,4,[mode as u8,i as u8,0,255]),pose:Some(KeyPose{width:90.0,height:35.0,center_x:0.0,center_y:-350.0})}),
        down:None,beam:Some(KeyBeam{image:image(5,30,[255,255,255,255]),offset:7,colour:[255,100,90,255]})
    }).collect())));
    assert_eq!(gear.for_mode(8,false).unwrap()[0].0,6);
    assert_eq!(gear.for_mode(8,true).unwrap()[0].0,8);
    assert!(apply_gear(&mut skin,&gear,true,true).unwrap().is_empty());
    let row=&skin.rows[0].1;
    assert!(row.contains(&("Colour1".into(),"2,3,4,255".into())));
    assert!(row.contains(&("HitPosition".into(),"335".into())));
    assert!(skin.images.contains_key("gear-8k-key7.png"));
    assert!(skin.images.contains_key("mania-stage-hint@2x.png"));
    assert!(skin.images["mania-stage-hint@2x.png"].pixels().any(|pixel| pixel[1] == 255 && pixel[3] == 255));
    assert!(skin.images.contains_key("scorebar-colour.png"));
    let mut zip=zip::ZipArchive::new(Cursor::new(archive_bytes(&skin,"Gear test","Test").unwrap())).unwrap();
    let mut ini=String::new();zip.by_name("skin.ini").unwrap().read_to_string(&mut ini).unwrap();
    assert!(ini.contains("StageLight: mania-stage-light-8k"));assert!(ini.contains("KeyImage0D: gear-1k-key0"));
    assert_eq!(ini.matches("JudgementLine: 0").count(), 3);
    assert_eq!(ini.matches("UpsideDown: 1").count(),3);
}
