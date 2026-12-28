use super::{Root, created_at, directory_identity, links};
use crate::agent::dirs;
use links::Directory;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct Scope {
    database: Directory,
    home: Directory,
    closed: Vec<PathBuf>,
    linked: Vec<Directory>,
}

impl Scope {
    pub(super) fn load(
        database: Option<PathBuf>,
        paths: Vec<PathBuf>,
        closed: Vec<PathBuf>,
    ) -> Option<Arc<Self>> {
        links::probe(move || {
            let database = Directory::inspect(database?.canonicalize().ok()?)?;
            let home = Directory::inspect(std::env::home_dir()?.canonicalize().ok()?)?;
            let linked = links::inspect(paths)?;
            Some(Arc::new(Self { database, home, closed, linked }))
        })
    }

    pub(super) fn project(self: &Arc<Self>, path: &str) -> Option<(Root, Directory)> {
        if path.chars().any(char::is_control) {
            return None;
        }
        let scope = self.clone();
        let path = path.to_owned();
        links::probe(move || scope.inspect(&path))
    }

    fn inspect(&self, path: &str) -> Option<(Root, Directory)> {
        #[cfg(all(test, unix))]
        super::tests::wait_at(path);

        let real = dirs::real_folder(path).ok()?;
        if real.to_str()?.chars().any(char::is_control) || dirs::private_folder(&real, true) {
            return None;
        }
        let directory = Directory::inspect(real.clone())?;
        let meta = real.symlink_metadata().ok()?;
        let (dev, ino) = directory_identity(&meta)?;
        if (dev, ino) != directory.identity()
            || directory.contains(&self.home)
            || self.database.overlaps(&directory)
            || self.closed.iter().any(|p| real.starts_with(p) || p.starts_with(&real))
            || self.linked.iter().any(|link| link.overlaps(&directory))
        {
            return None;
        }
        let name = real.file_name()?.to_str()?.to_owned();
        let root = Root { id: String::new(), name, path: real, dev, ino, created: created_at(&meta) };
        super::super::folder_access::can_open(&root).then_some((root, directory))
    }
}
