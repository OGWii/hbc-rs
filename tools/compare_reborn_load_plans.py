"""Compare in-memory DOL and ELF plans with inert Reborn copy observations."""
from __future__ import annotations

import argparse
from itertools import product
from pathlib import Path
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc

C_HEAD = r"""
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
typedef uint32_t u32;
typedef uint8_t u8;
typedef uintptr_t entry_point;
#include "elf_abi.h"
#define LD_MIN_ADDR 0x80003400u
#define LD_MAX_ADDR 0x8132fc00u
#define gprintf(...) ((void)0)
#define DCFlushRange(...) ((void)0)
#define ICInvalidateRange(...) ((void)0)
static void copy_intent(u32 address, const u8 *image, const u8 *base,
                        u32 file_size, u32 mem_size, int executable) {
    printf("|%u,%u,%u,%u,%u", address, (u32)(image-base), file_size, mem_size, executable);
}
"""
C_MAIN = r"""
int main(void) {
    unsigned kind, start0, start1, off0, off1, n0, n1, extra;
    while (scanf("%u %u %u %u %u %u %u %u",
                 &kind,&start0,&start1,&off0,&off1,&n0,&n1,&extra)==8) {
        entry_point entry;
        union { u32 align; u8 bytes[512]; } fixture = {0};
        if (kind==0) {
            dolheader h = {0};
            h.text_pos[3]=off0; h.data_pos[1]=off1;
            h.text_start[3]=start0; h.data_start[1]=start1;
            h.text_size[3]=n0; h.data_size[1]=n1;
            h.entry_point=start0;
            memcpy(fixture.bytes,&h,sizeof h);
            if (!reloc_dol(&entry,fixture.bytes,sizeof fixture.bytes,true)) return 2;
        } else {
            Elf32_Ehdr h = {0};
            Elf32_Phdr p[3] = {0};
            h.e_phnum=3;
            h.e_phentsize=sizeof(Elf32_Phdr);
            h.e_phoff=sizeof h;
            h.e_entry=start0;
            p[0].p_type=PT_LOAD;
            p[0].p_offset=off0; p[0].p_paddr=start0;
            p[0].p_filesz=n0; p[0].p_memsz=n0; p[0].p_flags=PF_X;
            p[2].p_type=PT_LOAD;
            p[2].p_offset=off1; p[2].p_paddr=start1;
            p[2].p_filesz=n1; p[2].p_memsz=n1+extra; p[2].p_flags=PF_W;
            memcpy(fixture.bytes,&h,sizeof h);
            memcpy(fixture.bytes+sizeof h,&p,sizeof p);
            if (!reloc_elf(&entry,fixture.bytes,sizeof fixture.bytes,true)) return 3;
        }
        printf("|%u\n",(u32)entry);
    }
    return ferror(stdin) || ferror(stdout);
}
"""
RUST = r"""
use hbc_rs::loader::{parse_dol, parse_elf32_ppc, EXECUTABLE_MEMORY};
fn put32(out: &mut [u8], at: usize, n: u32) { out[at..at+4].copy_from_slice(&n.to_be_bytes()); }
fn put16(out: &mut [u8], at: usize, n: u16) { out[at..at+2].copy_from_slice(&n.to_be_bytes()); }
fn main() {
    for line in std::io::stdin().lines() {
        let args: Vec<u32> = line.unwrap().split_whitespace().map(|a|a.parse().unwrap()).collect();
        let &[kind,a,b,x,y,l,m,extra] = args.as_slice() else { panic!("fixture fields"); };
        let mut bytes=[0;512];
        let plan = if kind==0 {
            put32(&mut bytes,4*3,x); put32(&mut bytes,0x1c+4,y);
            put32(&mut bytes,0x48+4*3,a); put32(&mut bytes,0x64+4,b);
            put32(&mut bytes,0x90+4*3,l); put32(&mut bytes,0xac+4,m);
            put32(&mut bytes,0xe0,a);
            parse_dol(&bytes, Some(EXECUTABLE_MEMORY)).unwrap()
        } else {
            bytes[..7].copy_from_slice(b"\x7fELF\x01\x02\x01");
            put16(&mut bytes,16,2); put16(&mut bytes,18,20); put32(&mut bytes,20,1);
            put32(&mut bytes,24,a); put32(&mut bytes,28,52);
            put16(&mut bytes,40,52); put16(&mut bytes,42,32); put16(&mut bytes,44,3);
            for (i, dst, offset, n, capacity, flags) in [(0,a,x,l,l,1),(2,b,y,m,m+extra,2)] {
                let ph = 52+i*32;
                put32(&mut bytes,ph,1); put32(&mut bytes,ph+4,offset);
                put32(&mut bytes,ph+12,dst); put32(&mut bytes,ph+16,n);
                put32(&mut bytes,ph+20,capacity); put32(&mut bytes,ph+24,flags);
            }
            parse_elf32_ppc(&bytes, Some(EXECUTABLE_MEMORY)).unwrap()
        };
        assert!(plan.bss.is_none());
        for s in plan.segments {
            print!("|{},{},{},{},{}", s.address,s.file_range.start,
                   s.file_size,s.memory_size,u8::from(s.executable));
        }
        println!("|{}",plan.entry);
    }
}
"""


def reference(reborn, work):
    c = rc.pinned(reborn, "loader_reloc.c")
    (work / "elf_abi.h").write_text(rc.pinned(reborn, "elf_abi.h"))
    (work / "gctypes.h").write_text("typedef int32_t s32; typedef uint16_t u16;\n")
    decl = rc.between(c, "typedef struct _dolheader {", "\nstatic void patch_crt0")
    block = "\n".join((rc.function(c, "static bool dol_entry_ok ("),
                       rc.between(c, "static bool reloc_dol (", "\nstatic s8 is_valid_elf"),
                       rc.between(c, "static bool reloc_elf (", "\nbool loader_reloc (")))
    # Replace only writes and keep the original branch conditions and offsets.
    for marker, end, new in (
        ("memmove ((void *) dolfile->text_start[i]", "dolfile->text_size[i]);",
         "copy_intent(dolfile->text_start[i],addr+dolfile->text_pos[i],addr,"
         "dolfile->text_size[i],dolfile->text_size[i],1);"),
        ("memmove ((void*) dolfile->data_start[i]", "dolfile->data_size[i]);",
         "copy_intent(dolfile->data_start[i],addr+dolfile->data_pos[i],addr,"
         "dolfile->data_size[i],dolfile->data_size[i],0);"),
        ("memmove ((void *) phdrs[i].p_paddr", "phdrs[i].p_filesz);",
         "copy_intent(phdrs[i].p_paddr,image,addr,phdrs[i].p_filesz,"
         "phdrs[i].p_memsz,(phdrs[i].p_flags&PF_X)!=0);"),
    ):
        original = rc.between(block, marker, end) + end
        if block.count(original) != 1:
            raise ValueError("expected exactly one copy in pinned C")
        block = block.replace(original, new)
    if "memmove" in block:
        raise ValueError("unobserved copy")
    return "\n".join((C_HEAD, decl, block, C_MAIN))


def fixtures(kind):
    out, expected = [], []
    for a,b,x,y,l,m in product((0x80003400,0x80006000), (0x80008000,0x8000a000),
                               (0xe4,0x100), (0x150,0x180), (4,12,32), (1,7,29)):
        for extra in ((0,) if kind == 0 else (0,3,31)):
            address = lambda n: n if kind == 0 else n & 0x3fffffff
            out.append(f"{kind} {address(a)} {address(b)} {x} {y} {l} {m} {extra}\n")
            expected.append(f"|{a},{x},{l},{l},1|{b},{y},{m},{m+extra},0|{a}\n")
    return "".join(out).encode(), "".join(expected).encode(), len(out)


def run(reborn, output):
    rev = rc.snapshot(output)
    comparisons, bindings = [], {}
    with tempfile.TemporaryDirectory(prefix="hbc-load-plans-") as tmp:
        work = Path(tmp)
        (work / "reference.c").write_text(reference(reborn, work))
        subprocess.run(["cc","-std=c99","-Wall","-Wextra","-Werror",
                        "-Wno-int-to-pointer-cast","-I.","reference.c","-o","reference"],
                       cwd=work, check=True)
        executables = work / "reference", rc.build_candidate(work, RUST)
        c_hash, rust_hash = (ev.digest(file.read_bytes()) for file in executables)
        for kind, case, rid in ((0,"dol-copy-plan","HBC-API-LOADER-DOL-01"),
                                (1,"elf-copy-plan","HBC-API-LOADER-ELF-01")):
            payload, expected, count = fixtures(kind)
            outputs = [subprocess.check_output([binary], input=payload, timeout=30)
                       for binary in executables]
            if any(out != expected for out in outputs):
                raise ValueError(f"{case}: emitted copy observations did not match full fixture")
            comparisons.append(rc.comparison(case,c_hash,*outputs,count,inputs=payload))
            bindings[case]={rid:["c_rust_compare"]}
            print(case, count, "exact copy intentions")
    rc.write_receipt(output,rev,"reborn-load-plans",rust_hash,comparisons,bindings,Path(__file__))
    return all(x["success"] for x in comparisons)


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    parser.add_argument("--output",type=Path)
    args=parser.parse_args()
    raise SystemExit(0 if run(args.reborn,args.output) else 1)
