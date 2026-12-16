// Test adapter for the production model builder and CPU texture paths.
use super::*;
use std::io::{Read, Write};

fn rgb(part: &Part) -> u32 {
    let [r, g, b] = part.color;
    u32::from_be_bytes([0, r, g, b])
}

#[test]
fn observe() {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    let mut output = std::fs::File::create_new(&case).unwrap();
    let mut data = Vec::new();
    std::io::stdin().read_to_end(&mut data).unwrap();
    if case == "mii-texture-wrap" {
        assert!(data.len().is_multiple_of(64));
        for record in data.chunks_exact(64) {
            let [s, t] = Texture::decode(record).unwrap().wrap;
            writeln!(output, "{} {} {s} {t}", record[6], record[7]).unwrap();
        }
        return;
    }
    let res = Resource::attach(std::fs::read("face.rfl").unwrap()).unwrap();
    assert!(data.len().is_multiple_of(74));
    for (key, record) in data.chunks_exact(74).enumerate() {
        let raw: &RawMii = record.try_into().unwrap();
        if case == "mii-expression-masks" {
            for preview in [true, false] {
                // Playground reserves index 1 for the automatic expression.
                for expression in [0, 2, 3, 4, 5, 6, 7] {
                    let mask = Model::mask(&res, raw, expression, preview).unwrap();
                    output.write_all(&mask.image.pixels).unwrap();
                }
            }
        } else {
            assert_eq!(case, "mii-model-materials");
            let md = Model::build(&res, raw, false).unwrap();
            let face = &md.head[5].verts;
            assert_eq!(face.len(), 3);
            assert_eq!(md.body[2].color, md.body[4].color);
            writeln!(
                output,
                "{key} {:06x} {:06x} {:06x} {:06x} {:06x} {:06x} {} {} {} {} {} {} {}",
                rgb(&md.head[1]),
                rgb(&md.head[2]),
                rgb(&md.body[0]),
                rgb(&md.body[1]),
                rgb(&md.body[2]),
                rgb(&md.body[7]),
                (md.height * 1000.).round() as i32,
                md.top as i32,
                face[0].normal[2] as i32,
                face[1].uv[0] as i32,
                md.head[MASK_PART].verts.len(),
                md.head[NOSELINE_PART].verts.len(),
                md.head[GLASS_PART].verts.len(),
            )
            .unwrap();
        }
    }
}
