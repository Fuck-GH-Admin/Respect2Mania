"""Record public dependency metadata and a bounded API index, not game data."""
import json
from pathlib import Path
import re
import sys

metadata = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
for package in sorted(metadata["packages"], key=lambda p: p["name"]):
    node = nodes.get(package["id"], {})
    print(package["name"], package["version"], "license:", package.get("license"), "features:", ",".join(node.get("features", [])))
    if package["name"] not in {"unity-asset-binary", "unity-asset-core"}:
        continue
    print("Feature definitions:", json.dumps(package["features"], ensure_ascii=False, sort_keys=True))
    root = Path(package["manifest_path"]).parent / "src"
    # Discover exact signatures from the pinned crate sources, not speculative API guesses.
    wanted = re.compile(r"\bpub\s+(?:async\s+)?(?:fn|struct|enum)\s+(?:decode|decode_in|plan|select|new|load_path|load_bytes|parse_as_dict|parse_as_object|read_typetree|from_path|from_bytes|with_provider|set_provider|set_type_tree_provider|TpkProvider|Meter|Format|EnvOptions|Environment|Image|ObjectReader|Value|SerializedFile|SerializedFileParser|ObjectInfo|TypeTreeRegistry|object_bytes|find_object|load_bundle_from_memory)\b")
    for source in sorted(root.rglob("*.rs")):
        if not any(k in source.name for k in ("lib.rs", "parser", "types", "registry", "object", "typetree", "format", "value")):
            continue
        lines = source.read_text(encoding="utf-8").splitlines()
        for i, line in enumerate(lines):
            if not wanted.search(line):
                continue
            snippet = [line.strip()]
            for next_line in lines[i + 1:i + 10]:
                if "{" in snippet[-1] or ";" in snippet[-1]:
                    break
                snippet.append(next_line.strip())
            print(f"{source.relative_to(root)}:{i+1}: {' '.join(snippet)}")
