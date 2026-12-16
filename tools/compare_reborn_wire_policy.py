"""Compare pure Wiiload address filtering and stable status display decisions."""
import argparse
from itertools import product
from pathlib import Path
import re
import subprocess
import tempfile

import parity
import parity_evidence as ev
import reborn_compare as rc

CHECKS={
    "same-subnet": "HBC-API-WIILOAD-SUBNET-01",
    "stable-indicators": "HBC-API-WIILOAD-INDICATOR-01",
}


def reference(reborn):
    loader=rc.pinned(reborn,"loader.c")
    match,=re.findall(r"if \(\((sa\.sin_addr\.s_addr & 0xffff0000)\) != mask\)",loader)
    assignment,=re.findall(r"mask = (net_gethostip \(\) & 0xffff0000);",loader)
    main=rc.pinned(reborn,"main.c")
    a=main.index("widget_set_flag (&v_browser->widgets[2], WF_ENABLED,")
    b=main.index("if (bd & PADS_NET_INIT)",a)
    flag_calls=main[a:b]
    assert flag_calls.count("loader_tcp_initialized") == 1
    return r"""
#include <stdint.h>
#include <stdio.h>
#include <string.h>
struct { unsigned widgets[4]; } view;
#define v_browser (&view)
#define WF_ENABLED 1
#define widget_set_flag(slot, flag, active) (*(slot)=(active))
#define widget_toggle_flag(slot, flag) (*(slot)^=flag)
int main(int argc, char **argv) {
    unsigned x,y;
    if (argc != 2) return 1;
    while (scanf("%u %u", &x, &y) == 2) {
        if (!strcmp(argv[1], "same-subnet")) {
#define net_gethostip() y
            struct { struct { uint32_t s_addr; } sin_addr; } sa={{x}};
            uint32_t mask=/*MASK*/;
            printf("%d\n",(/*ADDRESS*/)==mask);
        } else {
#define loader_gecko_initialized() y
#define loader_tcp_initialized() x
#define loader_tcp_initializing() 0
            unsigned frame=1;
            /*CALLS*/
            printf("%u %u\n",view.widgets[3],view.widgets[2]);
        }
    }
    return ferror(stdin) || ferror(stdout);
}
""".replace("/*ADDRESS*/",match).replace("/*MASK*/",assignment).replace("/*CALLS*/",flag_calls)


RUST=r"""
use hbc_rs::wiiload::{ReceiverStatus, indicator_state, same_local_subnet_16};
fn main() {
    let subnet = std::env::args().nth(1).unwrap() == "same-subnet";
    for line in std::io::stdin().lines() {
        let values: Vec<u32> = line.unwrap().split_whitespace().map(|s| s.parse().unwrap()).collect();
        let [left, right] = values[..] else { panic!("two inputs") };
        if subnet {
            println!("{}", u8::from(same_local_subnet_16(left, right)));
        } else {
            let state = if left == 0 { ReceiverStatus::Stopped } else { ReceiverStatus::Listening };
            let flags = indicator_state(state, right != 0);
            println!("{} {}", u8::from(flags.network_active), u8::from(flags.gecko_active));
        }
    }
}
"""


def run(reborn, output):
    state=rc.snapshot(output)
    cases=[]
    with tempfile.TemporaryDirectory(prefix="hbc-wire-policy-") as folder:
        work=Path(folder)
        (work/"reference.c").write_text(reference(reborn))
        subprocess.run(["cc","-std=c11","-Wall","-Werror","reference.c","-o","reference"],
                       cwd=work,check=True)
        pair=(work/"reference",rc.build_candidate(work,RUST))
        c_hash,r_hash=(ev.digest(exe.read_bytes()) for exe in pair)
        addrs=[(a << 24) | (b << 16) | c for a,b,c in product(
            (0,10,127,172,192,223,239,255),(0,1,16,168,255),(0,25,65535))]
        for name, inputs in (("same-subnet",list(product(addrs,repeat=2))),
                             ("stable-indicators",list(product((0,1),repeat=2)))):
            data="".join(f"{l} {r}\n" for l,r in inputs).encode("ascii")
            c, rust=(subprocess.check_output([exe,name],input=data,timeout=30) for exe in pair)
            if any(len(out.splitlines())!=len(inputs) for out in (c,rust)):
                raise ValueError(f"{name}: incomplete matrix")
            cases.append(rc.comparison(name,c_hash,c,rust,len(inputs),inputs=data))
    rc.write_receipt(output,state,"reborn-wire-policy",r_hash,cases,
                     {name:{rid:["c_rust_compare"]} for name,rid in CHECKS.items()},Path(__file__))
    for result in cases:
        print(f'{result["case"]}: {result["fixtures"]} {"matched" if result["success"] else "differ"}')
    return all(result["success"] for result in cases)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--reborn",type=Path,default=parity.C_REBORN_SOURCE.parents[1])
    p.add_argument("--output",type=Path)
    a=p.parse_args()
    raise SystemExit(0 if run(a.reborn,a.output) else 1)
