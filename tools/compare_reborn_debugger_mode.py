#!/usr/bin/env python3
"""Compare the pinned C and Rust compile-selected debugger mode.

The C startup preprocessor and DEBUG_Init call are original source. The
adapter observes whether that call was compiled and which option it uses.
No debugger, USB adapter, listener, or PowerPC program runs in this probe.
"""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc

MODES = ("normal", "debug-no-stub", "disabled-guard", "usb-gecko")
CHECKS = {name: {"HBC-API-LIFECYCLE-DEBUGGER-MODE-01": ["c_rust_compare"]} for name in MODES}

C_HEAD = r"""
#include <stdio.h>
#include <stdlib.h>
static const char *mode="Off";
enum { USBGECKO_CHANNEL=1, GDBSTUB_DEVICE_USB=2 };
#define usb_isgeckoalive(...) 0
#define CON_EnableGecko(...) ((void)0)
#define DEBUG_Init(dev,ch) do {\
    if (dev != GDBSTUB_DEVICE_USB || ch != USBGECKO_CHANNEL) abort();\
    mode="UsbGecko";\
} while (0)
"""

RUST = r"""
#[allow(dead_code)]
mod lifecycle;
fn main() { println!("{:?}", lifecycle::debugger_mode()); }
"""


def reference(reborn):
    main = rc.pinned(reborn, "main.c")
    return "\n".join([
        C_HEAD,
        rc.between(main, "#ifdef DEBUG_APP\n//#define GDBSTUB", "#define WARN_SPLIT"),
        "int main(void) {",
        rc.between(main, "#ifdef DEBUG_APP\n\tif(usb_isgeckoalive", "\n\tAUDIO_Init(NULL);"),
        "puts(mode); return ferror(stdout); }",
    ])


def checked_output(binary):
    token = subprocess.check_output([binary],timeout=15)
    if token not in (b"Off\n",b"UsbGecko\n",b"Network\n"):
        raise ValueError(f"unexpected observed mode: {token!r}")
    return token


def run(reborn,output):
    state=rc.snapshot(output)
    with tempfile.TemporaryDirectory(prefix="hbc-debugger-mode-") as directory:
        work=Path(directory)
        (work/"reference.c").write_text(reference(reborn))
        (work/"candidate.rs").write_text(RUST)
        shutil.copyfile(parity.ROOT/"src/platform/lifecycle.rs",work/"lifecycle.rs")
        cases = []
        rust_variants = {}
        cfg = ["--check-cfg=cfg(test)",
               '--check-cfg=cfg(feature, values("debugger-network","debugger-usb-gecko"))']
        for name,defines,rust_flags,ex in [
            ("normal",[],[],b"Off\n"),
            ("debug-no-stub",["DEBUG_APP"],[],b"Off\n"),
            ("disabled-guard",["GDBSTUB"],[],b"Off\n"),
            ("usb-gecko",["DEBUG_APP","GDBSTUB"],['feature="debugger-usb-gecko"'],b"UsbGecko\n"),
        ]:
            c,rust=(work/f"reference-{name}",work/f"candidate-{name}")
            subprocess.run(["cc","-std=c11","-Wall","-Werror",*["-D"+d for d in defines],
                            "reference.c","-o",c],cwd=work,check=True)
            flags=[part for flag in rust_flags for part in ("--cfg",flag)]
            subprocess.run(["rustc","--edition=2024",*cfg,
                            *flags,"candidate.rs","-o",rust],cwd=work,check=True)
            a,b=checked_output(c),checked_output(rust)
            if a!=ex or b!=ex:
                raise ValueError(f"{name}: expected {ex!r}; observed C={a!r}; Rust={b!r}")
            digest=ev.digest(rust.read_bytes())
            rust_variants[name]=digest
            cases.append(rc.comparison(name,ev.digest(c.read_bytes()),a,b,1)
                         | {"rust_variant_sha256":digest})
            print(f"{name}: {b.decode().strip()}")
        rust_extra=work/"candidate-network"
        subprocess.run(["rustc","--edition=2024",*cfg,
                        "--cfg",'feature="debugger-network"',"candidate.rs","-o",rust_extra],cwd=work,check=True)
        if checked_output(rust_extra)!=b"Network\n":
            raise ValueError("wrong Rust-only network mode")
        extra_hash=ev.digest(rust_extra.read_bytes())
        print(f"Network mode is a Rust-only feature; no comparison credit. Artifact {extra_hash}")
        cases[-1]["rust_network_mode_outside_scope"]={"value":"Network","artifact_sha256":extra_hash}
        # Four compile variants are required. Bind the comparison build to a
        # deterministic manifest; each case still reports its actual binaries.
        manifest=work/"rust-variants.json"
        manifest.write_text(json.dumps(rust_variants,sort_keys=True,separators=(",",":")))
        rust_hash=ev.digest(manifest.read_bytes())
    rc.write_receipt(output,state,"debugger-mode-manifest",rust_hash,cases,CHECKS,Path(__file__))
    return all(case["success"] for case in cases)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    p.add_argument("--output",type=Path,help="New scoped receipt directory from clean inputs")
    args=p.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
