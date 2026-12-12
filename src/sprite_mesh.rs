//! Tight Sprite geometry, not a general Unity Mesh importer.
//! Modern Unity 2019+ VertexFormat layout. Textures are top-down RGBA; authored UV is bottom-up.
use image::RgbaImage;
use std::io;
const MAX_VERTICES:usize=65_536;
const MAX_TRIANGLES:usize=100_000;
const MAX_PIXELS:u64=16_777_216;
const MAX_RASTER_WORK:u64=134_217_728;
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s)}
#[derive(Clone,Copy,Debug)]
pub struct Channel{pub stream:usize,pub offset:usize,pub format:u8,pub dimension:u8}
#[derive(Clone,Copy,Debug)]
pub struct SubMesh{pub first_byte:usize,pub index_count:usize,pub topology:u8,pub base_vertex:usize}
#[derive(Clone,Debug)]
pub struct Mesh{pub positions:Vec<[f64;3]>,pub uv:Option<Vec<[f64;2]>>,pub triangles:Vec<[usize;3]>}
fn format_size(format:u8)->io::Result<usize>{
    match format{0|10|11=>Ok(4),1|4|5|8|9=>Ok(2),2|3|6|7=>Ok(1),_=>Err(invalid("Unsupported modern Unity vertex format"))}
}
fn half(v:u16)->f64{
    let sign=if v&0x8000==0{1.0}else{-1.0};let exp=(v>>10)&31;let mantissa=v&1023;
    match exp{0=>sign*f64::from(mantissa)*2f64.powi(-24),31=>if mantissa==0{sign*f64::INFINITY}else{f64::NAN},
        _=>sign*(1.0+f64::from(mantissa)/1024.0)*2f64.powi(i32::from(exp)-15)}
}
fn value(format:u8,data:&[u8],little:bool)->io::Result<f64>{
    let n=format_size(format)?;
    let data=data.get(..n).ok_or_else(||invalid("Truncated vertex component"))?;
    let word=||if little{u16::from_le_bytes([data[0],data[1]])}else{u16::from_be_bytes([data[0],data[1]])};
    let dword=||if little{u32::from_le_bytes(data.try_into().unwrap())}else{u32::from_be_bytes(data.try_into().unwrap())};
    let out=match format{
        0=>f64::from(f32::from_bits(dword())),1=>half(word()),
        2=>f64::from(data[0])/255.0,3=>(f64::from(data[0]as i8)/127.0).max(-1.0),
        4=>f64::from(word())/65535.0,5=>(f64::from(word()as i16)/32767.0).max(-1.0),
        6=>f64::from(data[0]),7=>f64::from(data[0]as i8),8=>f64::from(word()),9=>f64::from(word()as i16),
        10=>f64::from(dword()),11=>f64::from(dword()as i32),_=>unreachable!(),
    };
    if !out.is_finite(){return Err(invalid("Nonfinite vertex component"));}Ok(out)
}
pub fn decode_vertices(channels:&[Channel],count:usize,data:&[u8],little:bool)->io::Result<(Vec<[f64;3]>,Option<Vec<[f64;2]>>)>{
    if count==0||count>MAX_VERTICES||channels.is_empty()||channels.len()>32||channels.iter().any(|c|c.stream>=16){
        return Err(invalid("Invalid Sprite vertex layout"));
    }
    let streams=channels.iter().map(|c|c.stream).max().unwrap()+1;
    let mut layouts=vec![(0usize,0usize);streams];
    let mut offset=0usize;
    for stream in 0..streams{
        let mut stride=0usize;
        for c in channels.iter().filter(|c|c.stream==stream&&c.dimension&15!=0){
            let d=usize::from(c.dimension&15);if d>4{return Err(invalid("Invalid vertex channel dimension"));}
            stride=stride.checked_add(d*format_size(c.format)?).ok_or_else(||invalid("Vertex stride overflow"))?;
        }
        for c in channels.iter().filter(|c|c.stream==stream&&c.dimension&15!=0){
            if c.offset.checked_add(usize::from(c.dimension&15)*format_size(c.format)?).is_none_or(|end|end>stride){
                return Err(invalid("Vertex channel exceeds stride"));
            }
        }
        layouts[stream]=(offset,stride);
        let end=offset.checked_add(count.checked_mul(stride).ok_or_else(||invalid("Vertex stream size overflow"))?).ok_or_else(||invalid("Vertex stream offset overflow"))?;
        if end>data.len(){return Err(invalid("Truncated vertex stream"));}
        offset=end.checked_add(15).ok_or_else(||invalid("Vertex alignment overflow"))?&!15;
    }
    fn read<const N:usize>(c:Channel,count:usize,layouts:&[(usize,usize)],data:&[u8],little:bool)->io::Result<Vec<[f64;N]>>{
        if usize::from(c.dimension&15)<N{return Err(invalid("Sprite vertex channel lacks components"));}
        let (offset,stride)=layouts[c.stream];
        let n=format_size(c.format)?;
        let mut result=Vec::with_capacity(count);
        for vertex in 0..count{
            let base=offset+vertex*stride+c.offset;let mut row=[0.0;N];
            for (i,item) in row.iter_mut().enumerate(){*item=value(c.format,data.get(base+i*n..).ok_or_else(||invalid("Invalid vertex offset"))?,little)?;}
            result.push(row);
        }
        Ok(result)
    }
    let position=read::<3>(channels[0],count,&layouts,data,little)?;
    let uv=channels.get(4).filter(|c|c.dimension&15!=0).map(|&c|read::<2>(c,count,&layouts,data,little)).transpose()?;
    Ok((position,uv))
}
pub fn decode_triangles(data:&[u8],submeshes:&[SubMesh],vertex_count:usize,little:bool)->io::Result<Vec<[usize;3]>>{
    if data.len()%2!=0||vertex_count==0||vertex_count>MAX_VERTICES||data.len()>1_200_000{return Err(invalid("Invalid Sprite index buffer"));}
    let indices=data.chunks_exact(2).map(|c|if little{u16::from_le_bytes([c[0],c[1]])}else{u16::from_be_bytes([c[0],c[1]])}).map(usize::from).collect::<Vec<_>>();
    let mut result=Vec::new();
    for sub in submeshes{
        if sub.first_byte%2!=0{return Err(invalid("Misaligned Sprite submesh index"));}
        let start=sub.first_byte/2;
        let end=start.checked_add(sub.index_count).ok_or_else(||invalid("Sprite index overflow"))?;
        let local=indices.get(start..end).ok_or_else(||invalid("Truncated Sprite submesh"))?;
        let mut append=|tri:[usize;3]|->io::Result<()>{
            let mut out=[0;3];
            for (dst,index) in out.iter_mut().zip(tri){*dst=index.checked_add(sub.base_vertex).filter(|n|*n<vertex_count).ok_or_else(||invalid("Sprite triangle index outside vertex buffer"))?;}
            if out[0]!=out[1]&&out[1]!=out[2]&&out[0]!=out[2]{
                if result.len()>=MAX_TRIANGLES{return Err(invalid("Sprite triangle budget exceeded"));}
                result.push(out);
            }
            Ok(())
        };
        match sub.topology{
            0 if local.len()%3==0=>for tri in local.chunks_exact(3){append([tri[0],tri[1],tri[2]])?;},
            1=>for (i,tri) in local.windows(3).enumerate(){append(if i%2==0{[tri[0],tri[1],tri[2]]}else{[tri[1],tri[0],tri[2]]})?;},
            2 if local.len()%4==0=>for q in local.chunks_exact(4){append([q[0],q[1],q[2]])?;append([q[0],q[2],q[3]])?;},
            _=>return Err(invalid("Unsupported or incomplete Sprite triangle topology")),
        }
    }
    if result.is_empty(){return Err(invalid("No Sprite triangles"));}Ok(result)
}
fn cross(a:[f64;2],b:[f64;2],p:[f64;2])->f64{(b[0]-a[0])*(p[1]-a[1])-(b[1]-a[1])*(p[0]-a[0])}
impl Mesh{
    fn planar_pixels(&self,units:f64)->io::Result<(Vec<[f64;2]>,[u32;2])>{
        if self.positions.is_empty()||self.positions.len()>MAX_VERTICES||self.triangles.is_empty()||self.triangles.len()>MAX_TRIANGLES||!units.is_finite()||units<=0.0{
            return Err(invalid("Invalid tight Sprite mesh"));
        }
        if self.positions.iter().flatten().any(|x|!x.is_finite()){return Err(invalid("Non-finite mesh position"));}
        let mut min=[f64::INFINITY;3];let mut max=[f64::NEG_INFINITY;3];
        for p in &self.positions{for i in 0..3{min[i]=min[i].min(p[i]);max[i]=max[i].max(p[i]);}}
        if (max[2]-min[2]).abs()>1e-5{return Err(invalid("Non-planar Sprite mesh"));}
        let w=((max[0]-min[0])*units).round_ties_even();let h=((max[1]-min[1])*units).round_ties_even();
        if !w.is_finite()||!h.is_finite()||w<1.0||h<1.0||w>8192.0||h>8192.0||w*h>MAX_PIXELS as f64{
            return Err(invalid("Tight Sprite canvas outside budget"));
        }
        let points=self.positions.iter().map(|p|[((p[0]-min[0])*units).round_ties_even(),h-((p[1]-min[1])*units).round_ties_even()]).collect();
        Ok((points,[w as u32,h as u32]))
    }
    /// Reconstruct UV triangles directly from full atlas, or apply a mask to the already
    /// unpacked rectangular sprite when the source has no usable UV channel.
    pub fn render(&self,atlas:&RgbaImage,unpacked:&RgbaImage,units:f64)->io::Result<RgbaImage>{
        self.render_atlas_rect(atlas, [atlas.width(), atlas.height()], [0, 0], unpacked, units)
    }

    /// Convert full-atlas UVs to pixels in the decoded part of the atlas.
    pub fn render_atlas_rect(
        &self, atlas: &RgbaImage, atlas_size: [u32; 2], origin: [u32; 2], unpacked: &RgbaImage, units: f64,
    ) -> io::Result<RgbaImage> {
        if origin[0].checked_add(atlas.width()).is_none_or(|right| right > atlas_size[0])
            || origin[1].checked_add(atlas.height()).is_none_or(|bottom| bottom > atlas_size[1]) {
            return Err(invalid("Tight Sprite region outside atlas"));
        }
        let (points,extent)=self.planar_pixels(units)?;
        let uv=self.uv.as_ref().filter(|v|v.iter().any(|p|p[0]!=0.0||p[1]!=0.0));
        if let Some(uv)=uv{
            if uv.len()!=points.len()||uv.iter().flatten().any(|v|!v.is_finite()||*v< -0.001||*v>1.001){
                return Err(invalid("Invalid Sprite atlas UV"));
            }
        }
        let [w,h]=if uv.is_some(){extent}else{[unpacked.width(),unpacked.height()]};
        if w==0||h==0||u64::from(w)*u64::from(h)>MAX_PIXELS||atlas.width()==0||atlas.height()==0{
            return Err(invalid("Invalid Sprite mesh render canvas"));
        }
        // Match the Python source mask's local positions when the rectangular canvas
        // differs by a rounding pixel. Do not stretch the polygon.
        let y_shift=f64::from(h)-f64::from(extent[1]);
        let points=if uv.is_some(){points}else{points.into_iter().map(|[x,y]|[x,y+y_shift]).collect()};
        let mut output=RgbaImage::new(w,h);let mut work=0u64;let mut triangles=0;
        for &[a,b,c] in &self.triangles{
            let [p,q,r]=[a,b,c].map(|i|points.get(i).copied().ok_or_else(||invalid("Sprite triangle index out of range")));
            let (p,q,r)=(p?,q?,r?);
            let area=cross(p,q,r);
            if area.abs()<1e-8{continue;}
            triangles+=1;
            let x0=p[0].min(q[0]).min(r[0]).floor().clamp(0.0,w as f64)as u32;
            let x1=p[0].max(q[0]).max(r[0]).ceil().clamp(0.0,w as f64)as u32;
            let y0=p[1].min(q[1]).min(r[1]).floor().clamp(0.0,h as f64)as u32;
            let y1=p[1].max(q[1]).max(r[1]).ceil().clamp(0.0,h as f64)as u32;
            work=work.checked_add(u64::from(x1-x0)*u64::from(y1-y0)).filter(|n|*n<=MAX_RASTER_WORK).ok_or_else(||invalid("Sprite raster work budget exceeded"))?;
            for y in y0..y1{for x in x0..x1{
                let point=[x as f64+0.5,y as f64+0.5];
                let weights=[cross(q,r,point)/area,cross(r,p,point)/area,cross(p,q,point)/area];
                if weights.iter().any(|&v|v< -1e-9){continue;}
                let pixel=if let Some(uv)=uv{
                    let coords=[uv[a],uv[b],uv[c]];
                    let u=(0..3).map(|i|coords[i][0]*weights[i]).sum::<f64>();
                    let v=(0..3).map(|i|coords[i][1]*weights[i]).sum::<f64>();
                    let sx = (u * f64::from(atlas_size[0])).floor() - f64::from(origin[0]);
                    let sy = ((1.0 - v) * f64::from(atlas_size[1])).floor() - f64::from(origin[1]);
                    let sx = sx.clamp(0.0, f64::from(atlas.width() - 1)) as u32;
                    let sy = sy.clamp(0.0, f64::from(atlas.height() - 1)) as u32;
                    *atlas.get_pixel(sx,sy)
                }else{*unpacked.get_pixel(x,y)};
                output.put_pixel(x,y,pixel);
            }}
        }
        if triangles==0{return Err(invalid("Degenerate Sprite mesh"));}
        Ok(output)
    }
}
