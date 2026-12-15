//! Shared read-only host I/O for the synthetic Reborn SD fixtures.
use hbc_rs::catalog::{CatalogStorage, DirectoryEntry};
use std::{fs, io};

#[derive(Default)]
pub(crate) struct Host {
    dir: Option<fs::ReadDir>,
    pub(crate) opened: usize,
    pub(crate) closed: usize,
    pub(crate) seen: usize,
}

impl Host {
    pub(crate) fn is_closed(&self) -> bool {
        self.dir.is_none() && self.opened == self.closed
    }
}

impl CatalogStorage for Host {
    type Error = io::Error;

    fn open_dir(&mut self, path: &str) -> io::Result<()> {
        assert!(self.dir.is_none());
        self.dir = Some(fs::read_dir(path)?);
        self.opened += 1;
        Ok(())
    }

    fn next_dir_entry(&mut self) -> io::Result<Option<DirectoryEntry>> {
        let Some(item) = self
            .dir
            .as_mut()
            .expect("open directory")
            .next()
            .transpose()?
        else {
            return Ok(None);
        };
        self.seen += 1;
        let kind = item.file_type()?;
        assert!(!kind.is_symlink(), "linked fixture entry");
        Ok(Some(DirectoryEntry {
            name: item.file_name().into_string().expect("UTF-8 fixture name"),
            is_directory: kind.is_dir(),
        }))
    }

    fn close_dir(&mut self) {
        assert!(self.dir.take().is_some());
        self.closed += 1;
    }

    fn file_size(&mut self, path: &str) -> io::Result<Option<u64>> {
        match fs::symlink_metadata(path) {
            Ok(info) if info.is_file() => Ok(Some(info.len())),
            Ok(_) => Err(io::Error::other("expected a regular fixture file")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read_file(&mut self, path: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        match self.file_size(path)? {
            Some(size) if size <= limit as u64 => fs::read(path).map(Some),
            _ => Ok(None),
        }
    }
}
