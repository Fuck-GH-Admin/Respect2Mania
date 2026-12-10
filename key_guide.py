"""Sample the installed SteamIngameKeyGuide overlay in the supported button modes."""

from dataclasses import dataclass

from converter import dereference, walk
from source_preview import Scene, decode_scene


KEYS_BY_MODE = {
    4: ("a","s","semicolon","quote"),
    5: ("a","s","d","semicolon","quote"),
    6: ("a","s","d","l","semicolon","quote"),
    8: ("a","s","d","l","semicolon","quote"),
}


@dataclass(frozen=True)
class KeyGuide:
    scenes: dict[int,Scene]

    def duration(self, mode):
        scene = self.scenes.get(mode)
        return scene.clips[0].duration if scene and scene.clips else 0

    def layers(self, mode, time):
        return self.scenes[mode].layers(time) if 0 <= time < self.duration(mode) else ()


def extract_key_guide(file):
    root = next((reader for reader in file.objects.values()
                 if reader.type.name=="GameObject" and reader.peek_name()=="SteamIngameKeyGuide"),None)
    atlas = next((reader for reader in file.objects.values()
                  if reader.type.name=="SpriteAtlas" and reader.peek_name()=="KeyGuide"),None)
    if root is None or atlas is None:
        return None
    root_ptr = dereference(file,{"m_FileID":0,"m_PathID":root.path_id})
    nodes = tuple(walk(root_ptr))
    animation = next(item for item in nodes[0][1] if item.type.name=="Animation")
    clips = {clip.deref().peek_name():clip for clip in animation.deref_parse_as_object().m_Animations if clip}
    glyphs = {sprite.deref().peek_name():sprite for sprite in atlas.parse_as_object().m_PackedSprites}
    branches = {
        path[-1]:next(item for item in items if item.type.name=="Transform")
        .deref_parse_as_object().m_GameObject.m_PathID
        for path,items in nodes if len(path)==2
    }
    scenes = {}
    for mode,keys in KEYS_BY_MODE.items():
        branch = f"{mode}b"
        clip = clips.get(f"KeyGuide{branch}")
        if not clip or branch not in branches:
            continue
        labels = {f"Track{index}":name for index,name in enumerate(keys,1)}
        labels.update(SideTrackL="leftshift_side",SideTrackR="rightshift_side")
        if mode==5:
            labels["Track31"] = "l"
        if mode==8:
            labels.update(TrackL="c",TrackR="comma")
        if not all(name in glyphs for name in labels.values()):
            continue
        overrides = {item.m_PathID:glyphs[labels[path[-1]]]
                     for path,items in nodes if len(path)==3 and path[1]==branch and path[-1] in labels
                     for item in items if item.type.name=="SpriteRenderer"}
        scene = decode_scene(root_ptr,omit=set(branches.values())-{branches[branch]},
                             active_roots={branches[branch]},sprite_overrides=overrides,
                             clip_sets={animation.m_PathID:[(clip.deref_parse_as_dict(),None)]})
        if scene.clips and len(overrides)==len(labels):
            scenes[mode]=scene
    return KeyGuide(scenes) if scenes else None
