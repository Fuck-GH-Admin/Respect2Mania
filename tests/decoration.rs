use image::{Rgba,RgbaImage};
use respect2mania::{decoration::*,gear::Affine,scene_render::{Bounds,Blend,Layer},osk::{Skin,archive_bytes}};
use std::{io::Cursor,sync::Arc};
fn b(l:f64,bt:f64,r:f64,t:f64)->Bounds{Bounds{left:l,bottom:bt,right:r,top:t}}
fn path(s:&str)->Vec<String>{s.split('/').map(str::to_owned).collect()}
fn art(color:[u8;4])->Arc<RgbaImage>{Arc::new(RgbaImage::from_pixel(2,2,Rgba(color)))}
#[test]
fn authored_slot_filter_and_timing(){
    assert_eq!(classify(&path("Root/GearPanel/GearLeft"),b(-300.,-100.,-200.,100.)),Some(Slot::Left));
    assert_eq!(classify(&path("Root/GearPanel/Bottom"),b(-100.,-450.,100.,-400.)),Some(Slot::Bottom));
    assert_eq!(classify(&path("Root/FgPanel/btn4"),b(-900.,-100.,-400.,100.)),None);
    assert_eq!(classify(&path("Root/GearPanel/SpeedNumber"),b(-300.,-100.,-250.,100.)),None);
    assert_eq!(loop_period(&[30.,40.]).unwrap(),120.);
    assert_eq!(sample_count(120.).unwrap(),40);
    assert_eq!(sample_count(3600.).unwrap(),360);
    assert!(sample_count(f64::NAN).is_err());
}
#[test]
fn dynamic_slot_packed_frames_and_zip(){
    let layer=Layer{image:art([255,0,0,255]),matrix:Affine([1.,0.,0.,1.,-260.,0.]),rect:b(-10.,-10.,10.,10.),order:0,colour:[255;4],blend:Blend::Over,slice:None,clip_bottom:None};
    let frames=[art([255,0,0,255]),art([0,255,0,255])].into_iter().map(|image|FrameArt{image,pivot:[0.5,0.5],slice:None}).collect();
    let source=AnimatedLayer{base:layer,frames,timing:Timing::Automatic{fps:10.,looping:true},opacity:None};
    let baked=bake_slot(Slot::Left,&[source],false).unwrap().unwrap();
    assert_eq!(baked.frames.len(),4);assert!(Arc::ptr_eq(&baked.frames[0],&baked.frames[1]));
    assert_ne!(baked.frames[0].png.as_slice(),baked.frames[2].png.as_slice());assert_eq!(baked.overlap,0);
    let frame=baked.decode_frame(0).unwrap();
    assert!(frame.pixels().any(|p|p[0]==255&&p[3]>0));
    let packed = PackedFrame::encode(&frame).unwrap();
    let mut skin=Skin::default();
    skin.encoded_images.insert("mania-stage-left-0.png".into(),packed.png.clone());
    skin.encoded_images.insert("mania-stage-left-1.png".into(),packed.png);
    let zip=zip::ZipArchive::new(Cursor::new(archive_bytes(&skin,"Decorations","Test").unwrap())).unwrap();
    assert_eq!(zip.len(),3);
    skin.extra.insert("MANIA-STAGE-LEFT-0.PNG".into(),vec![1]);
    assert!(archive_bytes(&skin,"Decorations","Test").is_err());
}
#[test]
fn beat_opacity_and_empty_slot(){
    let base=Layer{image:art([255;4]),matrix:Affine([1.,0.,0.,1.,0.,-400.]),rect:b(-1.,-1.,1.,1.),order:0,colour:[255;4],blend:Blend::Over,slice:None,clip_bottom:None};
    let animated=AnimatedLayer{base,frames:vec![],timing:Timing::Static,opacity:Some(BeatOpacity{cycles_per_measure:4.,mode:0})};
    let effect=bake_slot(Slot::Bottom,&[animated],false).unwrap().unwrap();
    assert!(effect.frames[0].alpha.is_none());assert!(effect.frames[1..].iter().any(|f|f.alpha.is_some()));
    assert!(bake_slot(Slot::Right,&[],false).unwrap().is_none());
}


#[test]
fn static_mask_range_inside_outside_and_cutoff(){
    let raw=RgbaImage::from_fn(2,1,|x,_|Rgba([0,0,0,if x==0{127}else{128}]));
    let threshold=threshold_mask(&raw,0.5).unwrap();
    assert_eq!(threshold.get_pixel(0,0)[3],0);assert_eq!(threshold.get_pixel(1,0)[3],255);
    let base=Layer{image:art([255;4]),matrix:Affine([1.,0.,0.,1.,0.,-400.]),rect:b(-10.,-10.,10.,10.),order:5,colour:[255;4],blend:Blend::Over,slice:None,clip_bottom:None};
    let source=AnimatedLayer{base:base.clone(),frames:vec![],timing:Timing::Static,opacity:None};
    let mask=StaticMask{layer:Layer{rect:b(-10.,-10.,0.,10.),..base.clone()},sorting_range:Some((4,5))};
    let inside=bake_slot_masked(Slot::Bottom,&[source.clone()],&[MaskMode::Inside],&[mask.clone()],false).unwrap().unwrap();
    let p=inside.frames[0].decode().unwrap();
    let bound=alpha_bounds(&p).unwrap();assert_eq!(bound[2]-bound[0],10);
    assert!(p.get_pixel(255,55)[3]>0);assert_eq!(p.get_pixel(265,55)[3],0);
    let outside=bake_slot_masked(Slot::Bottom,&[source.clone()],&[MaskMode::Outside],&[mask.clone()],false).unwrap().unwrap();
    let p=outside.frames[0].decode().unwrap();assert_eq!(p.get_pixel(255,55)[3],0);assert!(p.get_pixel(265,55)[3]>0);
    let unmatched=StaticMask{sorting_range:Some((5,10)),..mask};
    assert!(bake_slot_masked(Slot::Bottom,&[source],&[MaskMode::Inside],&[unmatched],false).unwrap().is_none());
}

#[test]
fn ping_pong_moves_the_mask_in_its_parent_space() {
    use respect2mania::{legacy_animation::{Clip, Node, Playback, Property, Scene, Track}, unity_curves::Keyframe};
    let node = |position, parent| Node { parent, position, scale: [1.0; 2], rotation: [0.0, 0.0, 0.0, 1.0], active: true };
    let scene = Scene {
        nodes: vec![node([0.0, -430.0], None), node([0.0, 0.0], Some(0)), node([-5.0, 0.0], Some(1))],
        clips: vec![Clip {
            duration: 0.5,
            playback: Playback::PingPong,
            tracks: vec![Track { node: 1, property: Property::Position(0), keys: vec![
                Keyframe::unweighted(0.0, 0.0, 20.0, 20.0),
                Keyframe::unweighted(0.5, 10.0, 20.0, 20.0),
            ] }],
        }],
    };
    let base = Layer {
        image: art([255; 4]), matrix: Affine::IDENTITY, rect: b(-10., -10., 10., 10.),
        order: 0, colour: [255; 4], blend: Blend::Over, slice: None, clip_bottom: None,
    };
    let painted = AnimatedLayer { base: base.clone(), frames: vec![], timing: Timing::Static, opacity: None };
    let mask = StaticMask { layer: Layer { rect: b(-5., -10., 5., 10.), ..base }, sorting_range: None };
    let stop = std::sync::atomic::AtomicBool::new(true);
    let cancelled = MotionBindings { scene: &scene, layers: &[(0, false)], masks: &[2], cancelled: Some(&stop) };
    let layers = [painted];
    let masks = [mask];
    let modes = [MaskMode::Inside];
    let error = bake_slot_with_motion(Slot::Bottom, &layers, &modes, &masks, false, &cancelled).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
    let bindings = MotionBindings { cancelled: None, ..cancelled };
    let result = bake_slot_with_motion(Slot::Bottom, &layers, &modes, &masks, false, &bindings).unwrap().unwrap();
    assert_eq!(result.frames.len(), 20);
    let first = result.frames[0].decode().unwrap();
    let turn = result.frames[10].decode().unwrap();
    let middle = result.frames[5].decode().unwrap();
    let return_middle = result.frames[15].decode().unwrap();
    assert_eq!(middle, return_middle);
    assert_eq!(first.get_pixel(254, 85)[3], 255);
    assert_eq!(first.get_pixel(265, 85)[3], 0);
    assert_eq!(turn.get_pixel(254, 85)[3], 0);
    assert_eq!(turn.get_pixel(265, 85)[3], 255);
}

#[test]
fn beat_clip_activates_children_and_holds_the_authored_step() {
    use respect2mania::{legacy_animation::{Clip, Node, Playback, Property, Scene, Track}, unity_curves::Keyframe};
    let root = Node { parent: None, position: [0.0; 2], scale: [1.0; 2], rotation: [0.0, 0.0, 0.0, 1.0], active: false };
    let scene = Scene {
        nodes: vec![root, Node { parent: Some(0), active: true, ..root }],
        clips: vec![Clip { duration: 0.5, playback: Playback::Beat { rate: 2.0, idle: None }, tracks: vec![
            Track { node: 0, property: Property::Active, keys: vec![
                Keyframe::unweighted(0.0, 0.0, 0.0, 0.0), Keyframe::unweighted(0.25, 1.0, 0.0, 0.0),
            ] },
            Track { node: 1, property: Property::Colour(0), keys: vec![Keyframe::unweighted(0.5, 0.75, 0.0, 0.0)] },
        ] }],
    };
    assert_eq!(scene.potentially_visible(), [true, true]);
    let clips = scene.clips_for([1]);
    assert!(!scene.sample(&clips, 0.49, 1.0).unwrap()[1].active);
    let poses = scene.sample(&clips, 0.6, 1.0).unwrap();
    assert!(poses[1].active);
    assert_eq!(poses[1].style.colour[0], Some(0.75));
}
