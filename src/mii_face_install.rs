//! Safe SD-only counterpart to Reborn's HOME > HBC > Save Mii faces.
//! It never attempts to open another title, alter IOS, or write Mii records.
use crate::mii_native::{MAX_ARCHIVE, Resource};
use alloc::{format, vec::Vec};

pub(crate) const SOURCE: &str = "mii-import/RFL_Res.dat";
pub(crate) const DESTINATION: &str = "mii/RFL_Res.dat";

pub(crate) trait Storage {
    type Error;
    fn exists(&self, path: &str) -> Result<bool, Self::Error>;
    fn read(&mut self, path: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error>;
    fn ensure_dir(&mut self, path: &str) -> Result<(), Self::Error>;
    /// False means a collision: the existing file is not owned by us.
    fn write_new(&mut self, path: &str, bytes: &[u8]) -> Result<bool, Self::Error>;
    /// Must refuse a destination that already exists.
    fn rename_new(&mut self, temp: &str, destination: &str) -> Result<(), Self::Error>;
    fn remove_owned(&mut self, path: &str) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Saved,
    AlreadyPresent,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error<E> {
    MissingSource,
    InvalidSource,
    InvalidDestination,
    NoTempName,
    VerificationFailed,
    DestinationUncertain,
    Storage(E),
    Cleanup(E),
}

pub(crate) fn save<S: Storage>(storage: &mut S) -> Result<(Outcome, Resource), Error<S::Error>> {
    if storage.exists(DESTINATION).map_err(Error::Storage)? {
        return storage
            .read(DESTINATION, MAX_ARCHIVE)
            .map_err(Error::Storage)?
            .and_then(|data| Resource::attach(data).ok())
            .filter(Resource::has_face_assets)
            .map(|resource| (Outcome::AlreadyPresent, resource))
            .ok_or(Error::InvalidDestination);
    }
    let exists = storage.exists(SOURCE).map_err(Error::Storage)?;
    let source = storage
        .read(SOURCE, MAX_ARCHIVE)
        .map_err(Error::Storage)?
        .ok_or(if exists {
            Error::InvalidSource
        } else {
            Error::MissingSource
        })?;
    let resource = Resource::attach(source).map_err(|_| Error::InvalidSource)?;
    if !resource.has_face_assets() {
        return Err(Error::InvalidSource);
    }
    storage.ensure_dir("mii").map_err(Error::Storage)?;
    for index in 0..8 {
        let path = format!("mii/.rfl-save-{index}.tmp");
        if !storage
            .write_new(&path, resource.bytes())
            .map_err(Error::Storage)?
        {
            continue;
        }
        let finish = (|| {
            // Close and read the exact temporary bytes before publishing
            // them under the launcher's resource filename.
            let readback = storage
                .read(&path, resource.bytes().len())
                .map_err(Error::Storage)?;
            if readback.as_deref() != Some(resource.bytes()) {
                return Err(Error::VerificationFailed);
            }
            storage
                .rename_new(&path, DESTINATION)
                .map_err(Error::Storage)
        })();
        if let Err(error) = finish {
            // If FAT published the new name before a rename error, both
            // names can still reference the same chain. Never unlink that
            // temp file on uncertain publication.
            if !matches!(storage.exists(DESTINATION), Ok(false)) {
                return Err(Error::DestinationUncertain);
            }
            storage.remove_owned(&path).map_err(Error::Cleanup)?;
            return Err(error);
        }
        return Ok((Outcome::Saved, resource));
    }
    Err(Error::NoTempName)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeMap, string::String};

    #[derive(Default)]
    struct Card {
        files: BTreeMap<String, Vec<u8>>,
        corrupt_write: bool,
        late_destination: bool,
        created_dir: bool,
    }

    impl Storage for Card {
        type Error = &'static str;
        fn exists(&self, path: &str) -> Result<bool, Self::Error> {
            Ok(self.files.contains_key(path))
        }
        fn read(&mut self, path: &str, limit: usize) -> Result<Option<Vec<u8>>, Self::Error> {
            Ok(self
                .files
                .get(path)
                .filter(|data| data.len() <= limit)
                .cloned())
        }
        fn ensure_dir(&mut self, _: &str) -> Result<(), Self::Error> {
            self.created_dir = true;
            Ok(())
        }
        fn write_new(&mut self, path: &str, data: &[u8]) -> Result<bool, Self::Error> {
            if self.files.contains_key(path) {
                return Ok(false);
            }
            let mut data = data.to_vec();
            if self.corrupt_write {
                data[0] ^= 1;
            }
            self.files.insert(path.into(), data);
            Ok(true)
        }
        fn rename_new(&mut self, from: &str, to: &str) -> Result<(), Self::Error> {
            if self.late_destination {
                self.files.insert(to.into(), alloc::vec![42]);
            }
            if self.files.contains_key(to) {
                return Err("exists");
            }
            let data = self.files.remove(from).ok_or("missing")?;
            self.files.insert(to.into(), data);
            Ok(())
        }
        fn remove_owned(&mut self, path: &str) -> Result<(), Self::Error> {
            self.files.remove(path);
            Ok(())
        }
    }
    fn pack() -> Vec<u8> {
        // Valid container structure with fake member bytes. Real member
        // decoding is covered by the separate native renderer checks.
        let mut data = alloc::vec![0;76];
        data[..4].copy_from_slice(&[0, 18, 3, 0x9d]);
        for i in 0..18 {
            let start = data.len() as u32;
            data[4 + i * 4..8 + i * 4].copy_from_slice(&start.to_be_bytes());
            let n = 80_u16;
            data.extend_from_slice(&n.to_be_bytes());
            data.extend_from_slice(&[0; 2]);
            for offset in 0..=u32::from(n) {
                data.extend_from_slice(&offset.to_be_bytes());
            }
            data.extend_from_slice(&[0; 80]);
        }
        data
    }

    #[test]
    fn installs_verifies_and_preserves_staging_and_unowned_files() {
        let mut card = Card::default();
        card.files.insert(SOURCE.into(), pack());
        card.files
            .insert("mii/.rfl-save-0.tmp".into(), alloc::vec![7]);
        assert_eq!(save(&mut card).map(|x| x.0), Ok(Outcome::Saved));
        assert!(card.created_dir);
        assert_eq!(card.files[DESTINATION], pack());
        assert_eq!(card.files[SOURCE], pack());
        assert_eq!(card.files["mii/.rfl-save-0.tmp"], [7]);
        assert_eq!(card.files.len(), 3);
        assert_eq!(save(&mut card).map(|x| x.0), Ok(Outcome::AlreadyPresent));
    }

    #[test]
    fn missing_or_invalid_input_and_existing_corruption_do_not_modify_sd() {
        let mut card = Card::default();
        assert_eq!(save(&mut card).err(), Some(Error::MissingSource));
        card.files.insert(SOURCE.into(), alloc::vec![0;90]);
        assert_eq!(save(&mut card).err(), Some(Error::InvalidSource));
        card.files.insert(SOURCE.into(), pack());
        card.files.insert(DESTINATION.into(), alloc::vec![0;80]);
        assert_eq!(save(&mut card).err(), Some(Error::InvalidDestination));
        assert_eq!(card.files[DESTINATION], [0; 80]);
        assert!(!card.created_dir);
    }

    #[test]
    fn partial_readback_and_racing_destination_never_publish_or_overwrite() {
        let mut card = Card {
            corrupt_write: true,
            ..Card::default()
        };
        card.files.insert(SOURCE.into(), pack());
        assert_eq!(save(&mut card).err(), Some(Error::VerificationFailed));
        assert_eq!(card.files.len(), 1);
        card.corrupt_write = false;
        card.late_destination = true;
        assert_eq!(save(&mut card).err(), Some(Error::DestinationUncertain));
        assert_eq!(card.files[DESTINATION], [42]);
        assert_eq!(card.files.len(), 3);
        assert_eq!(card.files["mii/.rfl-save-0.tmp"], pack());
    }
}
