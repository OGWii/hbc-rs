"""Use the pinned Reborn XML getters and a host Mini-XML 3.3.1 build."""
from pathlib import Path
import subprocess

import parity_evidence as ev
from reborn_compare import function, pinned

# The Mini-XML v3.3.1 public header is identical to the Wii SDK header.
MXML_HEADER = "f1f5a412108284b22955b05b27ee53ad9092a3b36751219110b780827f46bb8f"


def getters(reborn: Path) -> str:
    source = pinned(reborn, "xml.c")
    return (function(source, "static const char *_get_cdata(")
            + function(source, "static const char *_get_elem_cdata("))


def build_reference(work: Path, mxml: Path, code: str, *, extra_flags=()) -> Path:
    mxml = mxml.resolve()
    if ev.digest((mxml / "mxml.h").read_bytes()) != MXML_HEADER:
        raise ValueError("expected the Mini-XML 3.3.1 header used by the Wii SDK")
    library = mxml / "libmxml.a"
    if not library.is_file():
        raise ValueError("build libmxml.a for the host in the Mini-XML source directory")
    (work / "reference.c").write_text(code, encoding="utf-8")
    subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I", str(mxml),
                    "reference.c", str(library), *extra_flags, "-o", "reference"], cwd=work, check=True)
    return work / "reference"
