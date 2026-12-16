"""Compare C extraction intents and Rust's memory-only plan, never write files."""
from __future__ import annotations

import argparse
from pathlib import Path
import subprocess
import tempfile
import zipfile

import compare_reborn_archive as archive
import parity
import parity_evidence as ev
import reborn_compare as rc

CHECKS = {
    "extraction-preflight": "HBC-API-EXTRACTION-PLAN-01",
    "extraction-operations": "HBC-API-EXTRACTION-OPERATIONS-01",
    "extraction-total": "HBC-API-EXTRACTION-TOTAL-01",
}
C = r"""
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "unzip.c"
typedef uint8_t u8;
typedef uint32_t u32;
typedef int mutex_t;
#ifndef PATH_MAX
#define PATH_MAX 512
#endif
#define open observe_open
#define write observe_write
#define close observe_close
#define gprintf(...) ((void)0)
#define LWP_MutexLock(...) ((void)0)
#define LWP_MutexUnlock(...) ((void)0)
static const char *app_path="Fixture";
static unsigned length;
static char file_name[PATH_MAX];
static int mkdir_hier(const char *path) {
    if (strncmp(path,"Fixture/",8)) abort();
    printf("M %s\n",path+8);
    return 0;
}
static int open(const char *path, int flags) {
    if (strncmp(path,"Fixture/",8) || flags!=(O_CREAT|O_WRONLY|O_TRUNC) || length || file_name[0]) abort();
    memcpy(file_name,path+8,strlen(path+8)+1);
    return 1;
}
static int write(int fd, const void *data, int size) {
    if (fd!=1 || !data || size<=0) abort();
    length+=(unsigned)size;
    return size;
}
static int close(int fd) {
    if (fd!=1 || !file_name[0]) abort();
    printf("F %s %u\n",file_name,length);
    length=0;
    file_name[0]=0;
    return 0;
}
"""
C_MAIN = r"""
int main(void) {
    static u8 data[65536];
    size_t n=fread(data,1,sizeof(data),stdin);
    if (!n || !feof(stdin) || ferror(stdin)) return 1;
    mutex_t mutex=0;
    u32 progress=0;
    if (!manage_extract_zip(data,(u32)n,&mutex,&progress) || file_name[0]) return 2;
    printf("T %u\n",progress);
    return ferror(stdout);
}
"""
RUST = r"""
use std::io::Read;
use hbc_rs::{archive::ZipArchive, management::*};
fn main() {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).unwrap();
    let archive = ZipArchive::parse(&bytes).unwrap();
    let plan = plan_extraction(&archive,
        ExtractionLimits { max_entries: 32, max_file_bytes: 24_000, max_total_bytes: 40_000 }
    ).unwrap();
    for operation in plan.operations() {
        match operation {
            ExtractionOperation::CreateDirectory { path } => println!("D {path}"),
            ExtractionOperation::WriteFile { path, archive_name, size } => {
                assert_eq!(path, archive_name);
                println!("F {path} {size}");
            }
        }
    }
    println!("T {}",plan.total_bytes());
}
"""


def cases():
    for method in (zipfile.ZIP_DEFLATED, zipfile.ZIP_STORED):
        for streamed in (False, True):
            for larger in (1, 8191, 8192, 8193, 16385):
                files = [("Demo/boot.elf", b"fixture"), ("Demo/a/b/data.bin", b"x" * larger),
                         ("Demo/a/readme.txt", b"ordinary"), ("Demo/c/file", b"one")]
                yield files, archive.pack(files, method, streamed)


def observe(raw, files, c):
    dirs, writes, total = set(), [], []
    for line in raw.decode("ascii").splitlines():
        fields = line.split(" ")
        if len(fields) == 2 and fields[0] == ("M" if c else "D"):
            if c:
                parts = fields[1].split("/")
                dirs.update("/".join(parts[:i]) for i in range(1,len(parts)+1))
            elif fields[1] in dirs:
                raise ValueError("duplicate planned directory")
            else:
                dirs.add(fields[1])
        elif len(fields) == 3 and fields[0] == "F":
            if fields[1].rsplit("/",1)[0] not in dirs:
                raise ValueError("write before parent is available")
            writes.append((fields[1], int(fields[2])))
        elif len(fields) == 2 and fields[0] == "T":
            total.append(int(fields[1]))
        else:
            raise ValueError("wrong extraction trace")
    expected = [(name,len(body)) for name,body in files]
    if total != [sum(n for _,n in expected)] or writes != expected or not dirs:
        raise ValueError("incomplete extraction trace")
    operations = [*(f"D {p}" for p in sorted(dirs)), *(f"F {p} {n}" for p,n in writes)]
    joined = "\n".join(operations)+"\n"
    return b"accepted\n", joined.encode(), f"{total[0]}\n".encode()


def run(reborn, output):
    state=rc.snapshot(output)
    all_input=bytearray()
    traces=[[bytearray() for _ in CHECKS] for _ in range(2)]
    with tempfile.TemporaryDirectory(prefix="hbc-extract-plan-") as directory:
        work=Path(directory)
        for name in ("unzip.c","unzip.h","unzip_io.c","unzip_io.h"):
            (work/name).write_text(rc.pinned(reborn,name))
        (work/"panic.h").write_text(
            "static void *pmalloc(size_t n){void *p=malloc(n); if(!p)abort(); return p;}\n")
        manage = rc.pinned(reborn,"manage.c")
        function = rc.between(manage, "static bool manage_extract_zip(", "static lwpq_t manage_queue;")
        (work/"reference.c").write_text(C+function+C_MAIN)
        subprocess.run(["cc","-std=c11","reference.c","unzip_io.c","-lz","-o","reference"],
                       cwd=work,check=True)
        executables=[work/"reference",rc.build_candidate(work,RUST)]
        c_hash,rust_hash=(ev.digest(exe.read_bytes()) for exe in executables)
        count=0
        for files, data in cases():
            count+=1
            all_input.extend(len(data).to_bytes(4,"big")+data)
            for i, exe in enumerate(executables):
                raw=subprocess.check_output([exe],input=data,cwd=work,timeout=10)
                for series, observation in zip(traces[i],observe(raw,files,i==0),strict=True):
                    series.extend(observation)
    results=[rc.comparison(name,c_hash,bytes(c),bytes(r),count,inputs=bytes(all_input))
             for name,c,r in zip(CHECKS,*traces,strict=True)]
    rc.write_receipt(output,state,"reborn-extraction-plan",rust_hash,results,
                     {name:{rid:["c_rust_compare"]} for name,rid in CHECKS.items()},Path(__file__))
    for result in results:
        print(f'{result["case"]}: {count} {"matched" if result["success"] else "differ"}')
    return all(result["success"] for result in results)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    p.add_argument("--output",type=Path)
    a=p.parse_args()
    raise SystemExit(0 if run(a.reborn,a.output) else 1)
