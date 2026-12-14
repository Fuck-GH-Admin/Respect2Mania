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
note_bundle = unityfs(entries)
(out / "note-prefab.bundle").write_bytes(note_bundle)
print("Synthetic note prefab: 11 CABs, original note extraction fixture")


def write_note_installation(game, bundle):
    """Place the synthetic note behind the normal Addressables installation layout."""
    aa = game / "DJMAX RESPECT V_Data" / "StreamingAssets" / "aa"
    platform = aa / "StandaloneWindows64"
    platform.mkdir(parents=True, exist_ok=True)
    bundle_name = "note-prefab.bundle"
    (platform / bundle_name).write_bytes(bundle)
    data = bytearray(12)
    null = 0xFFFFFFFF

    def words(*values):
        offset = len(data)
        data.extend(pack(f"<{len(values)}I", *values))
        return offset

    def block(payload):
        words(len(payload))
        offset = len(data)
        data.extend(payload)
        return offset

    def string(value):
        return block(value.encode("ascii"))

    primary = string("Skins/Notes/NoteFixture")
    internal = string("Assets/Fixture/Note.prefab")
    bundle_id = string(f"StandaloneWindows64/{bundle_name}")
    bundle_location = words(null, bundle_id, 0, null, 0, 0, null)
    dependencies = block(pack("<I", bundle_location))
    class_name = string("UnityEngine.GameObject")
    resource_type = words(null, class_name)
    location = words(primary, internal, 0, dependencies, 0, 0, resource_type)
    group = block(pack("<I", location))
    keys = block(pack("<II", primary, group))
    data[:12] = pack("<III", 0x0DE38942, 2, keys)
    (aa / "catalog.bin").write_bytes(data)


write_note_installation(out / "Fixture Game", note_bundle)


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


# Combo TextMesh + Font + Material graph. Ten asymmetric glyphs exercise crop
# coordinates and the TRANSVERSE flag; no commercial font asset is involved.
names=["container","root","root-tr","group","group-script","tween","digits","digits-tr",
       "mesh","renderer","font","material","texture"]
cab_names={name:"CAB-combo-"+name for name in names}
entries=[]
entries.append(obj("container",142,container_nodes,pack("<i",1)+string_bytes("Assets/Fixture/Combo.prefab")+ptr("container","root")))
entries.append(go("root","Root",["root-tr","group"]))
entries.append(tr("root-tr","root",["digits-tr"]))
entries.append(go("digits","Digits",["digits-tr","mesh","renderer"]))
entries.append(tr("digits-tr","digits",[]))
entries.append(obj("group-script",115,[(0,"MonoScript","Base",-1,0)]+string_nodes(1,"m_ClassName"),string_bytes("GroupTweener")))
group_nodes=[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"MonoScript","m_Script")
group_nodes+=vector_nodes(1,"m_subTweener",ptr_nodes(3,"MonoBehaviour","data"))
entries.append(obj("group",114,group_nodes,ptr("group","group-script")+pack("<i",1)+ptr("group","tween")))
entries.append(obj("tween",114,[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"GameObject","m_GameObject"),ptr("tween","digits")))
mesh_nodes=[(0,"TextMesh","Base",-1,0)]+ptr_nodes(1,"Font","m_Font")+scalar(1,"float","m_CharacterSize")+scalar(1,"int","m_Anchor")
entries.append(obj("mesh",102,mesh_nodes,ptr("mesh","font")+pack("<fi",1,3)))
renderer_nodes=[(0,"MeshRenderer","Base",-1,0)]+vector_nodes(1,"m_Materials",ptr_nodes(3,"Material","data"))
entries.append(obj("renderer",23,renderer_nodes,pack("<i",1)+ptr("renderer","material")))
font_nodes=[(0,"Font","Base",-1,0)]+sum((scalar(1,"float",name) for name in ["m_PixelScale","m_Ascent","m_Descent","m_Tracking"]),[])
character=[(3,"CharacterInfo","data",-1,0)]+scalar(4,"int","index")
character+=vec_fields(4,"Rectf","uv",["x","y","width","height"])+vec_fields(4,"Rectf","vert",["x","y","width","height"])
character+=scalar(4,"float","advance")+[(4,"bool","flipped",1,16384)]
font_nodes+=vector_nodes(1,"m_CharacterRects",character)
font_body=pack("<4fi",1,2,-1,1,10)
for digit in range(10):
    font_body+=pack("<i9fB",48+digit,digit/10,0,0.1,1,0,2,2,-2,2,int(digit==1))+bytes(3)
entries.append(obj("font",128,font_nodes,font_body))
material_nodes=[(0,"Material","Base",-1,0),(1,"UnityPropertySheet","m_SavedProperties",-1,0),
                (2,"map","m_TexEnvs",-1,0),(3,"Array","Array",-1,0),(4,"int","size",4,0),(4,"pair","data",-1,0)]
material_nodes+=string_nodes(5,"first")+[(5,"UnityTexEnv","second",12,0)]+ptr_nodes(6,"Texture","m_Texture")
entries.append(obj("material",21,material_nodes,pack("<i",1)+string_bytes("_MainTex")+ptr("material","texture")))
font_pixels=bytes(channel for row in [20,10] for digit in range(10) for column in [1,2] for channel in [digit,row,column,255])
entries.append(obj("texture",28,texture_nodes,pack("<iiii",20,2,4,len(font_pixels))+font_pixels))
(out / "combo-prefab.bundle").write_bytes(unityfs(entries))
print("Synthetic combo prefab: 10 atlas glyphs")


# Gear controller/transform fixture. Separate CABs exercise correct pointer owners.
names=["container","root","root-tr","buttons","buttons-script","gear-controller","gear-script",
       "idle","idle-tr","idle-renderer","active","active-tr","active-renderer","active-controller",
       "beam","beam-tr","beam-renderer","beam-controller","line","line-tr","line-renderer",
       "health","health-tr","health-renderer","hp","progress","sprite","texture"]
cab_names={name:"CAB-gear-"+name for name in names}
entries=[]
def gear_transform(owner,game_object,children,position=(0,0),father=None,scale=(1,1,1),rotation=(0,0,0,1)):
    nodes=[(0,"Transform","Base",-1,0)]+ptr_nodes(1,"GameObject","m_GameObject")
    nodes+=vector_nodes(1,"m_Children",ptr_nodes(3,"Transform","data"))+ptr_nodes(1,"Transform","m_Father")
    nodes+=vec_fields(1,"Vector3f","m_LocalPosition",["x","y","z"])
    nodes+=vec_fields(1,"Vector3f","m_LocalScale",["x","y","z"])
    nodes+=vec_fields(1,"Quaternionf","m_LocalRotation",["x","y","z","w"])
    body=ptr(owner,game_object)+pack("<i",len(children))+b"".join(ptr(owner,c) for c in children)
    body+=ptr(owner,father) if father else pack("<iq",0,0)
    body+=pack("<10f",*position,0,*scale,*rotation)
    return obj(owner,4,nodes,body)
def gear_renderer(owner,go_name,size,colour=(1,1,1,1),mask_mode=0,order=0):
    nodes=[(0,"SpriteRenderer","Base",-1,0)]+ptr_nodes(1,"GameObject","m_GameObject")+ptr_nodes(1,"Sprite","m_Sprite")
    nodes+=scalar(1,"int","m_FlipX")+scalar(1,"int","m_FlipY")+scalar(1,"int","m_DrawMode")
    nodes+=vec_fields(1,"Vector2f","m_Size",["x","y"])+vec_fields(1,"ColorRGBA","m_Color",["r","g","b","a"])
    nodes+=scalar(1,"int","m_MaskInteraction")+scalar(1,"int","m_SortingOrder")
    body=ptr(owner,go_name)+ptr(owner,"sprite")+pack("<3i6f2i",0,0,1,*size,*colour,mask_mode,order)
    return obj(owner,212,nodes,body)
def controller_owner(owner,go_name):
    return obj(owner,114,[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"GameObject","m_GameObject"),ptr(owner,go_name))
entries.append(obj("container",142,container_nodes,pack("<i",1)+string_bytes("Assets/Fixture/Gear.prefab")+ptr("container","root")))
entries.append(go("root","Root",["root-tr","buttons","gear-controller"]))
children=["idle-tr","active-tr","beam-tr","line-tr","health-tr"]
entries.append(gear_transform("root-tr","root",children))
for name,label,position,renderer_size in [
    ("idle","btn",(0,-350),(80,40)),("active","btnhit",(0,-350),(82,42)),
    ("beam","Beam",(0,-240),(20,120)),("line","JudgmentLine",(0,-214),(480,4)),
    ("health","Health",(0,0),(120,5))]:
    # Deliberately keep animator controller pointers out of the GameObject's component
    # list; Gear's named bindings point to them directly, as in the legacy reader.
    entries.append(go(name,label,[name+"-tr",name+"-renderer"]))
    entries.append(gear_transform(name+"-tr",name,[],position,"root-tr"))
    entries.append(gear_renderer(name+"-renderer",name,renderer_size))
entries.append(controller_owner("active-controller","active"))
entries.append(controller_owner("beam-controller","beam"))
entries.append(obj("buttons-script",115,[(0,"MonoScript","Base",-1,0)]+string_nodes(1,"m_ClassName"),string_bytes("SteamGearButtonsController")))
buttons_nodes=[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"MonoScript","m_Script")
row=[(3,"TrackButton","data",44,0)]+scalar(4,"int","m_keyMode")+scalar(4,"int","m_trackId")
row+=ptr_nodes(4,"GameObject","m_btnDefault")+ptr_nodes(4,"MonoBehaviour","m_btnPressAnim")+ptr_nodes(4,"MonoBehaviour","m_keyPressBarAnim")
buttons_nodes+=vector_nodes(1,"m_trackButtons",row)
tracks=[(mode,track) for mode,track_list in [(4,range(3,7)),(5,range(3,8)),(6,range(3,9)),(8,[10,3,4,5,6,7,8,11])] for track in track_list]
buttons_body=ptr("buttons","buttons-script")+pack("<i",len(tracks))
for mode,track in tracks:
    buttons_body+=pack("<ii",mode,track)+ptr("buttons","idle")+ptr("buttons","active-controller")+ptr("buttons","beam-controller")
entries.append(obj("buttons",114,buttons_nodes,buttons_body))
entries.append(obj("gear-script",115,[(0,"MonoScript","Base",-1,0)]+string_nodes(1,"m_ClassName"),string_bytes("SteamGearControllerV2")))
nodes=[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"MonoScript","m_Script")+ptr_nodes(1,"MonoBehaviour","m_hp")
entries.append(obj("gear-controller",114,nodes,ptr("gear-controller","gear-script")+ptr("gear-controller","hp")))
nodes=[(0,"MonoBehaviour","Base",-1,0)]+scalar(1,"int","m_Enabled")+ptr_nodes(1,"MonoBehaviour","m_spriteProgressBar")
entries.append(obj("hp",114,nodes,pack("<i",1)+ptr("hp","progress")))
entries.append(obj("progress",114,[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"SpriteRenderer","m_spriteBar"),ptr("progress","health-renderer")))
sprite_body=pack("<11f",0,0,2,2,0,0,0,0,0.5,0.5,100)+ptr("sprite","texture")+pack("<6fI",0,0,2,2,0,0,2)
entries.append(obj("sprite",213,sprite_nodes,sprite_body))
entries.append(obj("texture",28,texture_nodes,pack("<iiii",2,2,4,len(pixel_data))+pixel_data))
gear_entries=entries.copy()
gear_names=names.copy()
(out/"gear-prefab.bundle").write_bytes(unityfs(entries))
print("Synthetic Gear prefab: authored transforms, button bindings, beam and health")


# Tight Sprite modern vertex buffer with two streams, one Float32 position
# channel and one Float16 UV channel. Uses an asymmetric 4x4 atlas.
names=["sprite","texture"]
cab_names={name:"CAB-tight-"+name for name in names}
entries=[]
nodes=sprite_nodes.copy()
nodes += [(2,"VertexData","m_VertexData",-1,0)]+scalar(3,"UInt32","m_VertexCount")
channel=[(5,"ChannelInfo","data",4,0)]+[(6,"UInt8",name,1,0) for name in ["stream","offset","format","dimension"]]
nodes+=vector_nodes(3,"m_Channels",channel)
def typeless(level,name):
    return [(level,"TypelessData",name,-1,0),(level+1,"Array","Array",-1,0),
            (level+2,"int","size",4,0),(level+2,"UInt8","data",1,0)]
nodes+=typeless(3,"m_DataSize")
nodes+=typeless(2,"m_IndexBuffer")
submesh=[(4,"SubMesh","data",16,0)]+sum((scalar(5,"UInt32",name) for name in ["firstByte","indexCount","topology","baseVertex"]),[])
nodes+=vector_nodes(2,"m_SubMeshes",submesh)
vertex_data=b"".join(pack("<3f",*point) for point in [(0,0,0),(4,0,0),(0,4,0)])
vertex_data+=bytes((-len(vertex_data))%16)
vertex_data+=b"".join(pack("<2H",*uv) for uv in [(0,0),(0x3c00,0),(0,0x3c00)])
channels=bytes([0,0,0,3]+[0,0,0,0]*3+[1,0,1,2])
indices=pack("<3H",0,1,2)
body=pack("<11f",0,0,4,4,0,0,0,0,0.5,0.5,1)+ptr("sprite","texture")+pack("<6fI",0,0,4,4,0,0,0)
body+=pack("<II",3,5)+channels+pack("<i",len(vertex_data))+vertex_data
body+=pack("<i",len(indices))+indices+pack("<5I",1,0,3,0,0)
entries.append(obj("sprite",213,nodes,body))
pixel_data_tight=bytes(c for y in reversed(range(4)) for x in range(4) for c in [x,y,200,255])
entries.append(obj("texture",28,texture_nodes,pack("<iiii",4,4,4,len(pixel_data_tight))+pixel_data_tight))
(out/"tight-sprite.bundle").write_bytes(unityfs(entries))
print("Synthetic tight Sprite: position/UV streams and triangle index buffer")


# Add an independent idle decoration hierarchy to the previously generated Gear fixture.
# Existing CAB external reference indices remain unchanged (new names are appended).
names=gear_names+["panel","panel-tr","left","left-tr","left-renderer","left-animator","anim-script",
                  "bottom","bottom-tr","bottom-renderer","sprite-green","texture-green","mask-go","mask-tr","mask"]
cab_names={name:"CAB-gear-"+name for name in names}
entries=[entry for entry in gear_entries if entry[0] not in (cab_names["container"],cab_names["root-tr"],cab_names["health-tr"])]
entries.append(gear_transform("health-tr","health",[],(-245,-200),"root-tr",scale=(60,3,1),rotation=(0,0,2**-0.5,2**-0.5)))
entries.append(obj("container",142,container_nodes,pack("<i",1)+string_bytes("Assets/Fixture/DecorationGear.prefab")+ptr("container","root")))
entries.append(gear_transform("root-tr","root",["idle-tr","active-tr","beam-tr","line-tr","health-tr","panel-tr"]))
entries.append(go("panel","GearPanel",["panel-tr"]))
entries.append(gear_transform("panel-tr","panel",["left-tr","bottom-tr","mask-tr"],(0,0),"root-tr"))
entries.append(go("left","GearLeft",["left-tr","left-renderer","left-animator"]))
entries.append(gear_transform("left-tr","left",[],(-245,0),"panel-tr"))
entries.append(gear_renderer("left-renderer","left",(60,200),mask_mode=1,order=5))
entries.append(go("bottom","Bottom",["bottom-tr","bottom-renderer"]))
entries.append(gear_transform("bottom-tr","bottom",[],(0,-425),"panel-tr"))
entries.append(gear_renderer("bottom-renderer","bottom",(500,100)))
entries.append(obj("anim-script",115,[(0,"MonoScript","Base",-1,0)]+string_nodes(1,"m_ClassName"),string_bytes("SpriteAnimator")))
anim_nodes=[(0,"MonoBehaviour","Base",-1,0)]+ptr_nodes(1,"MonoScript","m_Script")+ptr_nodes(1,"SpriteRenderer","m_targetSprite")
anim_nodes+=scalar(1,"int","m_playAutomatically")+scalar(1,"int","m_looping")+scalar(1,"float","m_fps")
anim_nodes+=vector_nodes(1,"m_sprites",ptr_nodes(3,"Sprite","data"))
anim_body=ptr("left-animator","anim-script")+ptr("left-animator","left-renderer")+pack("<iifi",1,1,10,2)
anim_body+=ptr("left-animator","sprite")+ptr("left-animator","sprite-green")
entries.append(obj("left-animator",114,anim_nodes,anim_body))
sprite_body=pack("<11f",0,0,2,2,0,0,0,0,0.5,0.5,100)+ptr("sprite-green","texture-green")+pack("<6fI",0,0,2,2,0,0,2)
entries.append(obj("sprite-green",213,sprite_nodes,sprite_body))
green=bytes([0,255,0,255]*4)
entries.append(obj("texture-green",28,texture_nodes,pack("<iiii",2,2,4,len(green))+green))
entries.append(go("mask-go","DecoMask",["mask-tr","mask"]))
entries.append(gear_transform("mask-tr","mask-go",[],(-242.5,0),"panel-tr",scale=(1750,7500,1)))
mask_nodes=[(0,"SpriteMask","Base",-1,0)]+ptr_nodes(1,"GameObject","m_GameObject")+ptr_nodes(1,"Sprite","m_Sprite")
mask_nodes+=scalar(1,"int","m_Enabled")+scalar(1,"float","m_MaskAlphaCutoff")+scalar(1,"int","m_IsCustomRangeActive")
mask_nodes+=scalar(1,"int","m_BackSortingOrder")+scalar(1,"int","m_FrontSortingOrder")
mask_body=ptr("mask","mask-go")+ptr("mask","sprite-green")+pack("<if3i",1,0.5,1,4,5)
entries.append(obj("mask",331,mask_nodes,mask_body))
(out/"decoration-gear.bundle").write_bytes(unityfs(entries))
print("Synthetic Gear decoration prefab: overlapping side, looping SpriteAnimator and footer")


# Ogg signature + deliberately non-UTF8 bytes, not a decodable audio sample.
# This verifies exact TextAsset byte transport; decoding/playback is separate.
packs=out/"Packs"
packs.mkdir(exist_ok=True)
names=["container","fever-default","fever-alt","clear-maxcombo","clear-perfect","bad"]
cab_names={name:"CAB-sounds-"+name for name in names}
sources=[
    ("fever/default_fever_start.bytes","fever-default",b"OggS\xff\x80"),
    ("fever/alt_fever_start.bytes","fever-alt",b"OggS\x11\x80"),
    ("clear/default_maxcombo.bytes","clear-maxcombo",b"OggS\xfe\x01"),
    ("clear/default_perfectplay.bytes","clear-perfect",b"OggS\xfd\x02"),
    ("clear/bad_perfect.bytes","bad",b"not ogg"),
]
entries=[]
body=pack("<i",len(sources))
for address,name,data in sources:
    body+=string_bytes("assets/bundledatas/soundpack/"+address)+ptr("container",name)
    # TextAsset's binary m_Script is stored as a length-prefixed string in Unity.
    nodes=[(0,"TextAsset","Base",-1,0)]+string_nodes(1,"m_Name")+string_nodes(1,"m_Script")
    script=string_bytes(name)+pack("<i",len(data))+data+bytes((-len(data))%4)
    entries.append(obj(name,49,nodes,script))
entries.append(obj("container",142,container_nodes,body))
(packs/"synthetic-sounds.pack").write_bytes(unityfs(entries))
(packs/"not-a-unity-pack.txt").write_text("fixture noise",encoding="utf-8")
print("Synthetic binary soundpack: exact payload extraction, not decodable audio")
