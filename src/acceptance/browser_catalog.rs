//! PowerPC observations of the browser APIs and the real emulated SD adapter.

use crate::{
    app::{Action, AppController, BrowserLayout, Input},
    catalog::{AppEntry, AppKind, CatalogStorage, scan_apps},
    platform::storage::{FatStorage, StorageError},
};
use alloc::vec::Vec;

pub(super) fn fat_adapter(storage: &mut FatStorage) -> Result<(), &'static str> {
    const ROOT: &str = "apps/ThemeProbe";
    const META: &str = "apps/ThemeProbe/meta.xml";
    const XML: &[u8] = b"<app><name>Theme Probe</name></app>\n";
    if CatalogStorage::next_dir_entry(storage) != Err(StorageError::DirectoryNotOpen)
        || CatalogStorage::open_dir(storage, ROOT).is_err()
    {
        return Err("initial directory state or open");
    }
    let mut names = Vec::new();
    loop {
        match CatalogStorage::next_dir_entry(storage) {
            Ok(Some(entry)) if entry.name == "." || entry.name == ".." => (),
            Ok(Some(entry)) if !entry.is_directory && names.len() < 2 => names.push(entry.name),
            Ok(None) => break,
            _ => return Err("directory entry type, count or read"),
        }
    }
    names.sort_unstable();
    if names != ["meta.xml", "theme.zip"] {
        return Err("directory entries");
    }
    CatalogStorage::close_dir(storage);
    if CatalogStorage::next_dir_entry(storage) != Err(StorageError::DirectoryNotOpen)
        || CatalogStorage::open_dir(storage, "acceptance/missing").is_ok()
        || CatalogStorage::file_size(storage, META) != Ok(Some(XML.len() as u64))
        || CatalogStorage::file_size(storage, "acceptance/missing") != Ok(None)
        || CatalogStorage::read_file(storage, META, XML.len())
            .map(|bytes| bytes.as_deref() == Some(XML))
            != Ok(true)
        || CatalogStorage::read_file(storage, META, XML.len() - 1) != Ok(None)
        || CatalogStorage::read_file(storage, "acceptance/missing", XML.len()) != Ok(None)
    {
        return Err("close state, file size or bounded read");
    }
    let entries =
        scan_apps(storage, "apps", 64 * 1024, 64 * 1024).map_err(|_| "scan of emulated FAT")?;
    let [entry] = entries.as_slice() else {
        return Err("scan count");
    };
    if !entry.directory.eq_ignore_ascii_case("ThemeProbe")
        || entry.kind != AppKind::Theme
        || entry.size != include_bytes!("../../tests/fixtures/theme-valid.zip").len() as u64
        || entry.has_icon
        || entry
            .metadata
            .as_ref()
            .and_then(|meta| meta.name.as_deref())
            != Some("Theme Probe")
        || CatalogStorage::next_dir_entry(storage) != Err(StorageError::DirectoryNotOpen)
    {
        return Err("scan results or directory close");
    }
    Ok(())
}

pub(super) fn navigation(catalog: &[AppEntry]) -> Result<(), &'static str> {
    let mut controller = AppController::new();
    let page_is = |controller: &AppController, expected: &[&str]| {
        controller
            .visible_page(catalog)
            .into_iter()
            .map(|entry| entry.directory.as_str())
            .eq(expected.iter().copied())
    };
    if controller
        .visible_apps(catalog)
        .iter()
        .map(|entry| entry.directory.as_str())
        .ne([
            "app-0", "app-1", "app-2", "app-3", "app-4", "app-5", "app-6",
        ])
        || controller.browser_layout()
            != (BrowserLayout {
                columns: 1,
                rows: 5,
            })
        || controller.page_navigation(catalog).visible_count != 7
        || controller.page_navigation(catalog).has_previous()
        || !controller.page_navigation(catalog).has_next()
        || !page_is(&controller, &["app-0", "app-1", "app-2", "app-3", "app-4"])
    {
        return Err("initial list order, layout or page");
    }
    controller.handle(Input::Down, catalog);
    if controller.handle(Input::Right, catalog) != Action::None || controller.selected_index() != 1
    {
        return Err("disabled edge policy");
    }
    controller.set_edge_paging(true);
    if controller.handle(Input::Right, catalog) != Action::NextPage
        || controller.selected_app.as_deref() != Some("app-6")
        || controller.selected_index() != 6
        || controller.page_start() != 5
        || !controller.page_navigation(catalog).has_previous()
        || controller.page_navigation(catalog).has_next()
        || !page_is(&controller, &["app-5", "app-6"])
        || controller.handle(Input::Right, catalog) != Action::None
        || controller.handle(Input::Left, catalog) != Action::PreviousPage
        || controller.selected_index() != 1
    {
        return Err("ragged list endpoints or row retention");
    }
    controller.set_browser_layout(
        BrowserLayout {
            columns: 3,
            rows: 2,
        },
        catalog,
    );
    if controller.browser_layout()
        != (BrowserLayout {
            columns: 3,
            rows: 2,
        })
        || controller.page_navigation(catalog).capacity != 6
        || !page_is(
            &controller,
            &["app-0", "app-1", "app-2", "app-3", "app-4", "app-5"],
        )
    {
        return Err("grid layout or page");
    }
    controller.set_grid_columns(4, catalog);
    if controller.browser_layout().columns != 4
        || controller.page_navigation(catalog).capacity != 8
        || controller.selected_index() != 1
    {
        return Err("change grid columns and retain selection");
    }
    crate::browser_navigation::verify_reborn_edges()
}
