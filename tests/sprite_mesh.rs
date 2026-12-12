use image::{Rgba,RgbaImage};
use respect2mania::sprite_mesh::*;
#[test]
fn vertex_streams_float_half_and_alignment(){
    let mut data=vec![];
    for p in [[0f32,0.,0.],[2.,0.,0.],[0.,2.,0.]]{for n in p{data.extend(n.to_le_bytes());}}
    while data.len()%16!=0{data.push(0);}
    for uv in [[0u16,0],[0x3c00,0],[0,0x3c00]]{for n in uv{data.extend(n.to_le_bytes());}}
    let empty=Channel{stream:0,offset:0,format:0,dimension:0};
    let channels=[Channel{dimension:3,..empty},empty,empty,empty,Channel{stream:1,offset:0,format:1,dimension:2}];
    let (p,uv)=decode_vertices(&channels,3,&data,true).unwrap();
    assert_eq!(p,vec![[0.,0.,0.],[2.,0.,0.],[0.,2.,0.]]);
    assert_eq!(uv.unwrap(),vec![[0.,0.],[1.,0.],[0.,1.]]);
    assert!(decode_vertices(&channels,3,&data[..data.len()-1],true).is_err());
    let mut bad=channels;bad[0].offset=1;
    assert!(decode_vertices(&bad,3,&data,true).is_err());
}
#[test]
fn submesh_indices_and_base_vertex(){
    let data=[0u16,1,2,3].into_iter().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    let sub=SubMesh{first_byte:0,index_count:4,topology:2,base_vertex:1};
    assert_eq!(decode_triangles(&data,&[sub],5,true).unwrap(),vec![[1,2,3],[1,3,4]]);
    assert!(decode_triangles(&data,&[sub],4,true).is_err());
    assert!(decode_triangles(&data,&[SubMesh{first_byte:1,..sub}],5,true).is_err());
}
#[test]
fn tight_mask_and_uv_render(){
    let mesh=Mesh{positions:vec![[0.,0.,0.],[4.,0.,0.],[0.,4.,0.]],uv:None,triangles:vec![[0,1,2]]};
    let atlas=RgbaImage::from_fn(4,4,|x,y|Rgba([x as u8,y as u8,200,255]));
    let fill=RgbaImage::from_pixel(4,4,Rgba([255,0,0,255]));
    let mask=mesh.render(&atlas,&fill,1.0).unwrap();
    assert_eq!(mask.dimensions(),(4,4));assert_eq!(mask.get_pixel(0,3).0,[255,0,0,255]);assert_eq!(mask.get_pixel(3,0)[3],0);
    let mapped=Mesh{uv:Some(vec![[0.,0.],[1.,0.],[0.,1.]]),..mesh.clone()};
    let uv=mapped.render(&atlas,&fill,1.0).unwrap();
    assert_eq!(uv.get_pixel(0,3),atlas.get_pixel(0,3));assert_eq!(uv.get_pixel(3,0)[3],0);
    let bad=Mesh{triangles:vec![[0,1,9]],..mesh};
    assert!(bad.render(&atlas,&fill,1.0).is_err());
}
