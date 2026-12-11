"""Generate minimal, non-game Unity SerializedFile v17 and UnityFS v7 fixtures."""
from pathlib import Path
from struct import pack
import sys

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
# One TextAsset object, path ID 42, class ID 49. No embedded TypeTree:
# this probe tests metadata only, not object field decoding.
body = pack("<I", 4) + b"Test" + pack("<I", 4) + b"data"
meta = bytearray(b"2019.4.0f1\0")
meta += pack("<iBi", 19, 0, 1)
meta += pack("<iBh", 49, 0, -1) + bytes(16)
meta += pack("<i", 1)
while (20 + len(meta)) % 4:
    meta.append(0)
meta += pack("<qIIi", 42, 0, len(body), 0)
meta += pack("<ii", 0, 0) + b"\0"  # scripts, externals, user information
offset = (20 + len(meta) + 15) & ~15
header = pack(">IIII", len(meta), offset + len(body), 17, offset) + bytes(4)
asset = header + meta + bytes(offset - 20 - len(meta)) + body
(out / "fixture.assets").write_bytes(asset)

info = bytes(16) + pack(">I", 1)
info += pack(">IIH", len(asset), len(asset), 0)
info += pack(">IQQI", 1, 0, len(asset), 4) + b"CAB-respect2mania-fixture\0"
prefix = b"UnityFS\0" + pack(">I", 7) + b"2019.4.0f1\0" * 2
header_len = (len(prefix) + 20 + 15) & ~15
size = header_len + len(info) + len(asset)
header = prefix + pack(">QIII", size, len(info), len(info), 0x40)
bundle = header + bytes(header_len - len(header)) + info + asset
assert len(bundle) == size
(out / "fixture.bundle").write_bytes(bundle)
print(f"synthetic serialized={len(asset)} bundle={len(bundle)}")


# Embedded TypeTrees and a cross-file PPtr. These are deliberately minimal synthetic
# schemas, not replacements for the real game class definitions.
def node_blob(nodes):
    strings = bytearray()
    offsets = {}
    def string_offset(value):
        if value not in offsets:
            offsets[value] = len(strings)
            strings.extend(value.encode("ascii") + b"\0")
        return offsets[value]
    records = bytearray()
    for i, (level, type_name, name, size, flags) in enumerate(nodes):
        records += pack("<HBBIIiii", 1, level, 0, string_offset(type_name), string_offset(name), size, i, flags)
    return pack("<ii", len(nodes), len(strings)) + records + strings

def serialized(class_id, path_id, nodes, body, externals=()):
    meta = bytearray(b"2019.4.0f1\0")
    meta += pack("<iBi", 19, 1, 1)
    meta += pack("<iBh", class_id, 0, -1)
    if class_id == 114:
        meta += bytes(16)  # script ID for MonoBehaviour
    meta += bytes(16)
    meta += node_blob(nodes)
    meta += pack("<i", 1)
    while (20 + len(meta)) % 4:
        meta.append(0)
    meta += pack("<qIIi", path_id, 0, len(body), 0)
    meta += pack("<ii", 0, len(externals))
    for external in externals:
        meta += b"\0" + bytes(16) + pack("<i", 0) + external.encode("ascii") + b"\0"
    meta += b"\0"
    offset = (20 + len(meta) + 15) & ~15
    header = pack(">IIII", len(meta), offset + len(body), 17, offset) + bytes(4)
    return header + meta + bytes(offset - 20 - len(meta)) + body

def unityfs(entries):
    payload = b"".join(data for _, _, data in entries)
    info = bytes(16) + pack(">I", 1) + pack(">IIH", len(payload), len(payload), 0) + pack(">I", len(entries))
    offset = 0
    for name, flags, data in entries:
        info += pack(">QQI", offset, len(data), flags) + name.encode("ascii") + b"\0"
        offset += len(data)
    prefix = b"UnityFS\0" + pack(">I", 7) + b"2019.4.0f1\0" * 2
    first = (len(prefix) + 20 + 15) & ~15
    size = first + len(info) + len(payload)
    header = prefix + pack(">QIII", size, len(info), len(info), 0x40)
    return header + bytes(first - len(header)) + info + payload

source_nodes = [(0, "GameObject", "Base", -1, 0),
                (1, "PPtr<Texture2D>", "m_Texture", 12, 0),
                (2, "int", "m_FileID", 4, 0),
                (2, "SInt64", "m_PathID", 8, 0)]
texture_nodes = [(0, "Texture2D", "Base", -1, 0),
                 (1, "int", "m_Width", 4, 0),
                 (1, "int", "m_Height", 4, 0),
                 (1, "int", "m_TextureFormat", 4, 0),
                 (1, "TypelessData", "image data", -1, 0),
                 (2, "Array", "Array", -1, 0),
                 (3, "int", "size", 4, 0),
                 (3, "UInt8", "data", 1, 0)]
texture_bytes = bytes([255, 0, 0, 128, 0, 255, 0, 255])
source = serialized(1, 101, source_nodes, pack("<iq", 1, 202), ["archive:/CAB-graph-texture/CAB-graph-texture"])
texture = serialized(28, 202, texture_nodes, pack("<iiii", 1, 2, 4, len(texture_bytes)) + texture_bytes)
(out / "graph-source.bundle").write_bytes(unityfs([("CAB-graph-source", 4, source)]))
(out / "graph-texture.bundle").write_bytes(unityfs([("CAB-graph-texture", 4, texture), ("CAB-graph-texture.resS", 0, b"AXYZB")]))


# Separate CABs allow a tiny synthetic Prefab while testing every real PPtr hop.
names = ["container", "root", "source", "source-script", "controller", "note-go", "renderer", "sprite", "texture", "root-tr", "child-tr"]
cab_names = {name: "CAB-note-" + name for name in names}
def ptr(owner, target, path_id=1):
    targets = [n for n in names if n != owner]
    return pack("<iq", 0 if target == owner else targets.index(target) + 1, path_id)
def ptr_nodes(level, kind, name):
    return [(level, "PPtr<"+kind+">", name, 12, 0), (level+1, "int", "m_FileID", 4, 0),
            (level+1, "SInt64", "m_PathID", 8, 0)]
def scalar(level, typ, name, size=4):
    return [(level,typ,name,size,0)]
def string_nodes(level,name):
    return [(level,"string",name,-1,0),(level+1,"Array","Array",-1,16384),
            (level+2,"int","size",4,0),(level+2,"char","data",1,0)]
def string_bytes(s):
    b=s.encode("utf-8")
    return pack("<i",len(b))+b+bytes((-len(b))%4)
def vector_nodes(level,name,element_nodes):
    return [(level,"vector",name,-1,0),(level+1,"Array","Array",-1,0),
            (level+2,"int","size",4,0)] + element_nodes
def vec_fields(level,kind,name,fields):
    return [(level,kind,name,4*len(fields),0)]+[(level+1,"float",f,4,0) for f in fields]
def obj(owner,cls,nodes,body):
    external=[cab_names[n] for n in names if n!=owner]
    return (cab_names[owner],4,serialized(cls,1,nodes,body,external))
def go(owner,name,components):
    nodes=[(0,"GameObject","Base",-1,0)]+string_nodes(1,"m_Name")
    nodes+=vector_nodes(1,"m_Component",[(3,"ComponentPair","data",12,0)]+ptr_nodes(4,"Component","component"))
    body=string_bytes(name)+pack("<i",len(components))+b"".join(ptr(owner,c) for c in components)
    return obj(owner,1,nodes,body)
def tr(owner,game_object,children):
    nodes=[(0,"Transform","Base",-1,0)]+ptr_nodes(1,"GameObject","m_GameObject")
    nodes+=vector_nodes(1,"m_Children",ptr_nodes(3,"Transform","data"))
    return obj(owner,4,nodes,ptr(owner,game_object)+pack("<i",len(children))+b"".join(ptr(owner,c) for c in children))
entries=[]
# The fixture uses the same pair/AssetInfo shape as a Unity AssetBundle container.
container_nodes=[(0,"AssetBundle","Base",-1,0),
    (1,"map","m_Container",-1,0),(2,"Array","Array",-1,0),(3,"int","size",4,0),
    (3,"pair","data",-1,0)]+string_nodes(4,"first")+[(4,"AssetInfo","second",12,0)]+ptr_nodes(5,"Object","asset")
entries.append(obj("container",142,container_nodes,pack("<i",1)+string_bytes("Assets/Fixture/Note.prefab")+ptr("container","root")))
entries.append(go("root","Root",["root-tr","source"]))
entries.append(tr("root-tr","root",["child-tr"]))
entries.append(go("note-go","SingleNoteSprite",["child-tr","renderer"]))
entries.append(tr("child-tr","note-go",[]))
entries.append(obj("source-script",115,[(0,"MonoScript","Base",-1,0)]+string_nodes(1,"m_ClassName"),string_bytes("SteamNoteSource")))
source_nodes=[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"MonoScript","m_Script")
source_body=ptr("source","source-script")
for field,tracks in [("m_key4NoteSources",range(3,7)),("m_key5NoteSource",range(3,8)),
                     ("m_key6NoteSource",range(3,9)),("m_lrSource",[10,11])]:
    tracks=list(tracks)
    row=[(3,"TrackSource","data",28,0)]+scalar(4,"int","TrackIndex")
    row+=ptr_nodes(4,"MonoBehaviour","TrackSingleNoteSource")+ptr_nodes(4,"MonoBehaviour","TrackLongNoteSource")
    source_nodes+=vector_nodes(1,field,row)
    source_body+=pack("<i",len(tracks))
    for track in tracks:
        source_body+=pack("<i",track)+ptr("source","controller")+ptr("source","controller")
entries.append(obj("source",114,source_nodes,source_body))
entries.append(obj("controller",114,[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"GameObject","m_GameObject"),ptr("controller","note-go")))
entries.append(obj("renderer",212,[(0,"SpriteRenderer","Base",-1,0)]+ptr_nodes(1,"Sprite","m_Sprite"),ptr("renderer","sprite")))
sprite_nodes=[(0,"Sprite","Base",-1,0)]+vec_fields(1,"Rectf","m_Rect",["x","y","width","height"])
sprite_nodes+=vec_fields(1,"Vector4f","m_Border",["x","y","z","w"])+vec_fields(1,"Vector2f","m_Pivot",["x","y"])
sprite_nodes+=scalar(1,"float","m_PixelsToUnits")+[(1,"SpriteRenderData","m_RD",-1,0)]
sprite_nodes+=ptr_nodes(2,"Texture2D","texture")+vec_fields(2,"Rectf","textureRect",["x","y","width","height"])
sprite_nodes+=vec_fields(2,"Vector2f","textureRectOffset",["x","y"])+scalar(2,"UInt32","settingsRaw")
sprite_body=pack("<11f",0,0,2,2,0,0,0,0,0.5,0.5,100)+ptr("sprite","texture")+pack("<6fI",0,0,2,2,0,0,2)
entries.append(obj("sprite",213,sprite_nodes,sprite_body))
pixel_data=bytes([255,0,0,128,255,0,0,128,0,255,0,255,0,255,0,255])
entries.append(obj("texture",28,texture_nodes,pack("<iiii",2,2,4,len(pixel_data))+pixel_data))
(out / "note-prefab.bundle").write_bytes(unityfs(entries))
print("Synthetic note prefab: 11 CABs, original note extraction fixture")


# Judgment and normal Coolbomb SpriteAnimator graph. Reuse the known Sprite/Texture
# schemas but give each CAB a new identity and exact external reference table.
names=["container","root","root-tr","max","max-tr","normal","normal-tr","renderer","animator","animator-script","sprite","texture"]
cab_names={name:"CAB-effect-"+name for name in names}
entries=[]
entries.append(obj("container",142,container_nodes,pack("<i",1)+string_bytes("Assets/Fixture/Effects.prefab")+ptr("container","root")))
entries.append(go("root","Root",["root-tr"]))
entries.append(tr("root-tr","root",["max-tr","normal-tr"]))
entries.append(go("max","MAX",["max-tr","renderer"]))
entries.append(tr("max-tr","max",[]))
entries.append(go("normal","Normal",["normal-tr","animator"]))
entries.append(tr("normal-tr","normal",[]))
entries.append(obj("renderer",212,[(0,"SpriteRenderer","Base",-1,0)]+ptr_nodes(1,"Sprite","m_Sprite"),ptr("renderer","sprite")))
entries.append(obj("animator-script",115,[(0,"MonoScript","Base",-1,0)]+string_nodes(1,"m_ClassName"),string_bytes("SpriteAnimator")))
anim_nodes=[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"MonoScript","m_Script")+scalar(1,"float","m_fps")
anim_nodes+=vector_nodes(1,"m_sprites",ptr_nodes(3,"Sprite","data"))
anim_body=ptr("animator","animator-script")+pack("<fi",30,2)+ptr("animator","sprite")+pack("<iq",0,0)
entries.append(obj("animator",114,anim_nodes,anim_body))
sprite_body=pack("<11f",0,0,2,2,0,0,0,0,0.5,0.5,100)+ptr("sprite","texture")+pack("<6fI",0,0,2,2,0,0,2)
entries.append(obj("sprite",213,sprite_nodes,sprite_body))
entries.append(obj("texture",28,texture_nodes,pack("<iiii",2,2,4,len(pixel_data))+pixel_data))
(out / "effect-prefab.bundle").write_bytes(unityfs(entries))
print("Synthetic effect prefab: judgment and normal SpriteAnimator")
