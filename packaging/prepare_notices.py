"""Collect the license files shipped by the installed runtime distributions."""

from importlib.metadata import distributions
from pathlib import Path
from shutil import copy2

from packaging.requirements import Requirement

output = Path("build/notices")
output.mkdir(parents=True, exist_ok=True)
copy2("LICENSE", output / "Respect2Mania-LICENSE")
copy2("packaging/THIRD_PARTY.md", output / "THIRD_PARTY.md")
packages = {d.metadata["Name"].casefold().replace("_", "-"): d for d in distributions()}
roots = [Requirement(line).name for line in Path("requirements.txt").read_text().splitlines() if line.strip()]
roots.append("pyinstaller")
visited = set()
while roots:
    name = roots.pop().casefold().replace("_", "-")
    if name in visited or name in ("fmod-toolkit", "pyfmodex"):
        continue
    visited.add(name)
    package = packages.get(name)
    if package is None:
        continue
    for requirement in map(Requirement, package.requires or ()):
        if requirement.marker is None or requirement.marker.evaluate({"extra": ""}):
            roots.append(requirement.name)
    folder = output / name
    for item in package.files or ():
        if not item.name.casefold().startswith(("license", "licence", "copying", "notice", "copyright")):
            if "licenses" not in item.parts:
                continue
        source = package.locate_file(item)
        if source.is_file():
            folder.mkdir(exist_ok=True)
            copy2(source, folder / item.name)
