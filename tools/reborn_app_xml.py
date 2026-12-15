"""Pinned app metadata routines for the host catalog and launch comparisons."""
from pathlib import Path

from reborn_compare import function, pinned
from reborn_xml import getters


def metadata_types(reborn: Path) -> str:
    header = pinned(reborn, "xml.h")
    start = header.index("typedef struct {")
    end = header.index("} meta_info;", start) + len("} meta_info;")
    return header[start:end] + "\n"


def metadata_functions(reborn: Path) -> str:
    source = pinned(reborn, "xml.c")
    return (function(source, "static inline char *_xmldup(")
            + getters(reborn)
            + function(source, "static char *_get_args(")
            + function(source, "meta_info *meta_parse(")
            + function(source, "void meta_free("))
