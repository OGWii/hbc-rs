//! Reborn reads one document level and only direct fields within that level.
use hbc_rs::metadata::{
    Rgba, parse_app_xml, parse_settings_xml, parse_theme_xml, parse_update_xml,
};

#[test]
fn document_roots_follow_reborn_and_retain_the_bare_root_extension() {
    // A declaration or processing instruction is Mini-XML's document node.
    // A wrapper without a declaration can itself be the document node.
    let declaration = "<?xml version=\"1.0\"?>";
    for (prefix, allow_wrapper) in [
        ("", true),
        ("\u{feff}", true),
        (declaration, false),
        ("\u{feff}<?xml version=\"1.0\"?>", false),
        ("<?xml version=\"1.0\"?><!-- comment -->", false),
        ("<?processor test?>", false),
        ("<!-- comment -->", false),
        (" \n", false),
    ] {
        for (depth, accepted) in [(0, true), (1, allow_wrapper), (2, false)] {
            let document = |name: &str| {
                format!(
                    "{prefix}{}<{name}/>{}",
                    "<wrapper>".repeat(depth),
                    "</wrapper>".repeat(depth)
                )
            };
            let app = document("app");
            let settings = document("hbc");
            let theme = document("theme");
            assert_eq!(parse_app_xml(&app).is_ok(), accepted, "{app}");
            assert_eq!(parse_update_xml(&app).is_ok(), accepted, "update: {app}");
            assert_eq!(
                parse_settings_xml(&settings).is_ok(),
                accepted,
                "{settings}"
            );
            assert_eq!(parse_theme_xml(&theme).is_ok(), accepted, "{theme}");
        }
    }
}

#[test]
fn app_metadata_selects_reborn_document_child_and_preserves_bare_root() {
    let body = concat!(
        "<app><name>Outer</name><app><name>Inner</name>",
        "<release_date>20200102</release_date></app></app>"
    );
    for prefix in ["", "\u{feff}"] {
        let parsed = parse_app_xml(&format!("{prefix}{body}")).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("Inner"));
        assert_eq!(parsed.release_date, Some(20200202010000));
    }
    let declared = format!("<?xml version='1.0'?>{body}");
    assert_eq!(
        parse_app_xml(&declared).unwrap().name.as_deref(),
        Some("Outer")
    );
    assert_eq!(
        parse_app_xml("<app><name>Plain</name></app>")
            .unwrap()
            .name
            .as_deref(),
        Some("Plain")
    );
}

#[test]
fn update_metadata_selects_reborn_document_child_values() {
    let wrapped = "<app><date>11</date><app><date>17</date><version>Inner</version></app></app>";
    for prefix in ["", "\u{feff}"] {
        let parsed = parse_update_xml(&format!("{prefix}{wrapped}")).unwrap();
        assert_eq!(parsed.version.as_deref(), Some("Inner"));
        assert_eq!(parsed.date, Some(17));
    }
    let declared = format!("<?xml version='1.0'?>{wrapped}");
    assert_eq!(parse_update_xml(&declared).unwrap().date, Some(11));
    assert_eq!(
        parse_update_xml("<app><version>Plain</version></app>")
            .unwrap()
            .version
            .as_deref(),
        Some("Plain")
    );
}

#[test]
fn theme_metadata_selects_reborn_document_child_flags_and_text() {
    let wrapped = concat!(
        "<theme><description>Outer</description><theme langs='ja'>",
        "<description>Inner</description></theme></theme>"
    );
    for prefix in ["", "\u{feff}"] {
        let parsed = parse_theme_xml(&format!("{prefix}{wrapped}")).unwrap();
        assert_eq!(parsed.description.as_deref(), Some("Inner"));
        assert_eq!(parsed.languages, ["ja"]);
    }
    let declared = format!("<?xml version='1.0'?>{wrapped}");
    let parsed = parse_theme_xml(&declared).unwrap();
    assert_eq!(parsed.description.as_deref(), Some("Outer"));
    assert!(parsed.languages.is_empty());
    assert_eq!(
        parse_theme_xml("<theme><description>Plain</description></theme>")
            .unwrap()
            .description
            .as_deref(),
        Some("Plain")
    );
}

#[test]
fn update_fields_are_not_read_from_extensions() {
    let metadata = parse_update_xml(concat!(
        "<?xml version=\"1.0\"?><app>",
        "<other><version>wrong</version><date>999</date><notes>wrong</notes>",
        "<uri>ignored</uri><hash>ignored</hash></other>",
        "<version> 2 </version><date> +42days</date><notes>First<!--split-->Second</notes>",
        "</app>"
    ))
    .unwrap();
    assert_eq!(metadata.version.as_deref(), Some(" 2 "));
    assert_eq!(metadata.date, Some(42));
    assert_eq!(metadata.notes.as_deref(), Some("First"));
    assert!(metadata.uri.is_none());
    assert!(metadata.hash.is_none());
}

#[test]
fn theme_fields_do_not_escape_their_level_and_hint_inherits_per_field() {
    let color = "<red>1</red><green>2</green><blue>3</blue><alpha>255</alpha>";
    let metadata = parse_theme_xml(&format!(
        "<?xml version='1.0'?><theme>
         <extra><description>wrong</description><font_color>{color}</font_color></extra>
         <description>Actual</description>
         <badge_new><extra><text>{color}</text></extra><fill>{color}</fill></badge_new>
         <badge_updated><fill><extra><red>15</red></extra>
          <green>2</green><blue>3</blue><alpha>255</alpha></fill></badge_updated>
         <font target='hint,label'><extra><file>wrong.ttf</file><size>81</size>
          <color>{color}</color></extra><file>real.ttf</file><size>14</size></font>
         <font target='hint'><size>13</size><color>{color}</color></font>
         <progress_gradient><extra><upper_left>{color}</upper_left></extra>
          <upper_right>{color}</upper_right><lower_left>{color}</lower_left>
          <lower_right>{color}</lower_right></progress_gradient></theme>"
    ))
    .unwrap();
    assert_eq!(metadata.description.as_deref(), Some("Actual"));
    assert_eq!(metadata.default_font.color, None);
    assert_eq!(metadata.badge_new.fill, Some(Rgba(1, 2, 3, 255)));
    assert_eq!(metadata.badge_new.text, None);
    assert_eq!(metadata.badge_updated.fill, None);
    assert_eq!(metadata.progress_gradient, None);
    assert_eq!(metadata.fonts.len(), 2);
    let (hint, label) = (&metadata.fonts[0], &metadata.fonts[1]);
    assert_eq!(hint.0, ["hint"]);
    assert_eq!(hint.1.file.as_deref(), Some("real.ttf"));
    assert_eq!(hint.1.size, Some(13));
    assert_eq!(hint.1.color, Some(Rgba(1, 2, 3, 255)));
    assert_eq!(label.0, ["label"]);
    assert_eq!(label.1.file.as_deref(), Some("real.ttf"));
    assert_eq!(label.1.size, Some(14));
    assert_eq!(label.1.color, None);
}

fn rgba(red: &str) -> String {
    format!("<red>{red}</red><green>23</green><blue>164</blue><alpha>255</alpha>")
}

#[test]
fn theme_color_uses_reborn_atoi_without_accepting_overflow_or_missing_data() {
    for value in ["letters", " ", "+", "-tail"] {
        let xml = format!("<theme><font_color>{}</font_color></theme>", rgba(value));
        assert_eq!(
            parse_theme_xml(&xml).unwrap().default_font.color,
            Some(Rgba(0, 23, 164, 255)),
            "{value:?}"
        );
    }
    for value in ["", "256", "-1", "4294967296", "18446744073709551616"] {
        let xml = format!("<theme><font_color>{}</font_color></theme>", rgba(value));
        assert_eq!(
            parse_theme_xml(&xml).unwrap().default_font.color,
            None,
            "{value:?}"
        );
    }
}

#[test]
fn no_color_means_inherit_for_fonts_only() {
    // The pinned xml.h reserves 0x0deadf00 for fonts. This remains a real
    // transparent color on badges, which do not use that marker.
    let reserved = "<red>13</red><green>234</green><blue>223</blue><alpha>0</alpha>";
    let xml = format!(
        "<theme><font_color>{reserved}</font_color>
         <font target='hint'><color>{}</color></font>
         <font target='hint'><color>{reserved}</color></font>
         <badge_new><fill>{reserved}</fill></badge_new></theme>",
        rgba("77")
    );
    let theme = parse_theme_xml(&xml).unwrap();
    assert_eq!(theme.default_font.color, None);
    assert_eq!(theme.fonts[0].1.color, Some(Rgba(77, 23, 164, 255)));
    assert_eq!(theme.badge_new.fill, Some(Rgba(13, 234, 223, 0)));
}

#[test]
fn gradient_preserves_reborn_vertex_order_for_four_distinct_corners() {
    let xml = format!(
        "<theme><progress_gradient>
         <upper_left>{}</upper_left><upper_right>{}</upper_right>
         <lower_right>{}</lower_right><lower_left>{}</lower_left>
         </progress_gradient></theme>",
        rgba("10"),
        rgba("11"),
        rgba("12"),
        rgba("13"),
    );
    let colors = parse_theme_xml(&xml).unwrap().progress_gradient.unwrap();
    assert_eq!(colors.map(|c| c.0), [10, 11, 13, 12]);
}
