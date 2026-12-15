//! Host data path for compare_reborn_catalog.py. No Dolphin or user media.
mod reborn_catalog_host;

use hbc_rs::{
    app::{AppController, BrowserLayout, Input},
    catalog::{AppEntry, AppKind, Filter, SortOrder, scan_apps, visible_entries},
    loader::EXECUTABLE_MEMORY,
    metadata::{AppMetadata, UserSettings},
    platform::input::InputFrame,
    png::decode_hbc_app_icon,
    runtime::AppRuntime,
    theme::MAX_THEME_ARCHIVE_BYTES,
};
use reborn_catalog_host::Host;
use std::{
    fs,
    io::{self, BufRead},
    path::Path,
};

fn hex(bytes: &[u8]) {
    if bytes.is_empty() {
        print!("-");
    }
    for byte in bytes {
        print!("{byte:02x}");
    }
}

fn metadata(folder: &str, m: &AppMetadata) {
    print!(
        "M {folder} {} {} {} {} ",
        m.release_date.map_or("-".into(), |n| n.to_string()),
        m.sort_id.map_or("-".into(), |n| n.to_string()),
        u8::from(m.ahb_access),
        u8::from(m.no_ios_reload),
    );
    for value in [
        &m.name,
        &m.author,
        &m.version,
        &m.short_description,
        &m.long_description,
    ] {
        hex(value.as_deref().unwrap_or_default().as_bytes());
        print!(" ");
    }
    // Reborn _get_args returns argslen without the final terminator.
    hex(m.arguments.join("\0").as_bytes());
    println!();
}

fn snapshot(host: &Host, entries: &[AppEntry]) {
    println!(
        "S {} {} {} {}",
        host.opened,
        host.seen,
        host.closed,
        entries.len()
    );
    for app in entries {
        let kind = match app.kind {
            AppKind::Elf => 0,
            AppKind::Dol => 1,
            AppKind::Theme => 2,
        };
        println!(
            "E {} {kind} {} {} {}",
            app.directory,
            app.size,
            u8::from(app.metadata.is_some()),
            u8::from(app.has_icon)
        );
        if let Some(m) = &app.metadata {
            metadata(&app.directory, m);
        }
        let path = Path::new("apps").join(&app.directory).join("icon.png");
        if path.try_exists().unwrap() {
            let image = decode_hbc_app_icon(&fs::read(path).unwrap());
            assert_eq!(image.is_ok(), app.has_icon);
            if let Ok(texture) = image {
                print!("I {} ", app.directory);
                hex(texture.as_bytes());
                println!();
            }
        }
    }
}

fn browser_row(kind: char, request: &str, ui: &AppController, entries: &[AppEntry]) {
    let layout = ui.browser_layout();
    let page = ui.page_navigation(entries);
    assert_eq!(ui.page_start(), page.start);
    print!(
        "{kind} {request} {} {} {} {} {} {} {} {} {}",
        ui.selected_app.as_deref().unwrap_or("-"),
        ui.selected_index(),
        ui.page_start(),
        layout.columns,
        layout.rows,
        page.capacity,
        page.visible_count,
        u8::from(page.has_previous()),
        u8::from(page.has_next()),
    );
    for app in ui.visible_page(entries) {
        print!(" {}", app.directory);
    }
    println!();
}

fn main() {
    let mut host = Host::default();
    let apps = scan_apps(
        &mut host,
        "apps",
        u64::from(EXECUTABLE_MEMORY.end - EXECUTABLE_MEMORY.start - 1),
        MAX_THEME_ARCHIVE_BYTES as u64,
    )
    .unwrap();
    assert!(host.is_closed());
    let mut runtime = AppRuntime::default();
    runtime.replace_catalog(apps.clone());
    assert_eq!(runtime.catalog(), apps);
    snapshot(&host, runtime.catalog());
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut fields = line.split_whitespace();
        let order: i32 = fields.next().unwrap().parse().unwrap();
        let width: usize = fields.next().unwrap().parse().unwrap();
        let folder = fields.next().unwrap();
        assert!(fields.next().is_none());
        runtime.load_settings(UserSettings {
            sort_order: order,
            selected_app: (folder != "-").then(|| folder.to_owned()),
            ..Default::default()
        });
        if width == 0 {
            let mut ui = runtime.controller().clone();
            if folder == "icons" {
                ui.filter = Filter::IconsOnly;
            }
            let visible = visible_entries(&apps, ui.filter, ui.sort);
            assert_eq!(ui.visible_apps(runtime.catalog()), visible);
            print!("O {line} {}", visible.len());
            for app in visible {
                print!(" {}", app.directory);
            }
            println!();
            continue;
        }
        runtime.set_widescreen(width == 4);
        if width != 1 {
            let actions = runtime.update(&InputFrame {
                pressed: vec![Input::ToggleBrowseMode],
                ..Default::default()
            });
            assert!(actions.is_empty());
        }
        // Rebuild the snapshot, including the interval when no entries are
        // available. A complete replacement must restore the same selection.
        let selected = runtime.controller().selected_app.clone();
        let index = runtime.controller().selected_index();
        runtime.replace_catalog(Vec::new());
        assert!(runtime.catalog().is_empty());
        assert!(runtime.controller().selected_app.is_none());
        runtime.replace_catalog(apps.clone());
        assert_eq!(runtime.catalog(), apps);
        assert_eq!(runtime.controller().selected_app, selected);
        assert_eq!(runtime.controller().selected_index(), index);
        browser_row('B', &line, runtime.controller(), runtime.catalog());

        let mut ui = AppController::new();
        ui.sort = match order {
            1 => SortOrder::ReleaseDate,
            2 => SortOrder::Custom,
            _ => SortOrder::Name,
        };
        ui.filter = if ui.sort == SortOrder::ReleaseDate {
            Filter::MetadataOnly
        } else {
            Filter::All
        };
        ui.selected_app = (folder != "-").then(|| folder.to_owned());
        ui.reconcile_catalog(&apps);
        assert_eq!(ui.selected_app, selected);
        assert_eq!(ui.selected_index(), index);
        ui.set_browser_layout(
            BrowserLayout {
                columns: width.min(3),
                rows: 5,
            },
            &apps,
        );
        if width != 1 {
            ui.set_grid_columns(width, &apps);
        }
        browser_row('D', &line, &ui, &apps);
    }
}
