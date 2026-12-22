//! Bounded desktop state. The Keychain binding and access revision scope
//! both files. A settings change never restores commands from another scope.
use std::path::PathBuf;
use std::sync::Arc;

use super::phone::{Target, ThreadRef};
use super::{Access, GatewaySetup};
use crate::platform::{private_fs, random};
use ring::aead::{Aad, LessSafeKey, Nonce};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[derive(Clone)]
pub(super) struct Store {
    dir: PathBuf,
    key: Arc<LessSafeKey>,
    revision: u64,
    generations: std::collections::HashMap<String, u64>,
    access: Arc<dyn Access>,
}
const LIMIT: u64 = 256 << 10;
impl Store {
    pub fn open(setup: &GatewaySetup) -> Option<Self> {
        let revision = setup.access.revision();
        if revision == 0 || setup.default_alias.is_none() {
            return None;
        }
        private_fs::check_private_dir(&setup.state_dir).ok()?;
        let view = setup.access.view();
        let generations = setup
            .routes
            .iter()
            .map(|r| r.alias.clone())
            .chain(setup.projects.iter().map(|p| p.alias.clone()))
            .map(|a| {
                let stamp = view.generation(&a);
                (a, stamp)
            })
            .collect();
        Some(Self {
            generations,
            dir: setup.state_dir.clone(),
            key: Arc::new(setup.account.local_key(setup.access.pairing_epoch())),
            revision,
            access: setup.access.clone(),
        })
    }
    pub fn stamp(&self, target: &Target) -> Option<u64> {
        let alias = match target {
            Target::Route(a) => a,
            Target::Thread(t) => &t.project,
            Target::Topic(_) => return None,
        };
        self.generations.get(alias).copied()
    }
    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, ()> {
        let Some(mut buf) =
            private_fs::read_private_opt(&self.dir.join(name), LIMIT).map_err(|_| ())?
        else {
            return Ok(None);
        };
        let (nonce, data) = buf.split_at_mut_checked(12).ok_or(())?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| ())?;
        let plain = self
            .key
            .open_in_place(nonce, Aad::from(name.as_bytes()), data)
            .map_err(|_| ())?;
        serde_json::from_slice(plain).map(Some).map_err(|_| ())
    }
    pub fn save(&self, name: &str, value: &impl Serialize) -> Result<(), ()> {
        let mut bytes = serde_json::to_vec(value).map_err(|_| ())?;
        if bytes.len() + 28 > LIMIT as usize {
            return Err(());
        }
        let nonce = random::<12>().map_err(|_| ())?;
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(name.as_bytes()),
                &mut bytes,
            )
            .map_err(|_| ())?;
        // Serialize the last access check and rename with forget/re-pair.
        let _guard = private_fs::lock_file_wait(
            &self.dir.join("desktop.lock"),
            std::time::Duration::from_millis(500),
        )
        .map_err(|_| ())?;
        if self.access.revision() != self.revision {
            return Err(());
        }
        private_fs::write_private_atomic(&self.dir, name, &[nonce.as_slice(), &bytes].concat())
            .map_err(|_| ())
    }
}

/// A local alias and optional project conversation. Never a Dot excerpt.
#[derive(Clone, Serialize, Deserialize)]
pub(super) enum Destination {
    Chat(String),
    Thread(String, String, String),
}
impl Destination {
    pub fn of(target: &Target) -> Option<Self> {
        match target {
            Target::Route(a) => Some(Self::Chat(a.clone())),
            Target::Thread(t) => Some(Self::Thread(
                t.project.clone(),
                t.thread_id.clone(),
                t.title.clone(),
            )),
            Target::Topic(_) => None,
        }
    }
    pub fn target(&self) -> Target {
        match self {
            Self::Chat(a) => Target::Route(a.clone()),
            Self::Thread(a, id, name) => Target::Thread(ThreadRef {
                project: a.clone(),
                thread_id: id.clone(),
                title: name.clone(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::tests::fakes::Grants;
    use crate::platform::private_fs::testdir::TempDir;
    use crate::wechat::Account;

    #[test]
    fn persisted_data_is_scoped_to_the_file_pairing_and_current_access() {
        let tmp = TempDir::new();
        let account = Account::new(
            "abc123-im-bot".into(),
            "owner@im.wechat".into(),
            "fixture".into(),
            String::new(),
        )
        .unwrap();
        let access = Arc::new(Grants::default());
        access.change_saved();
        let mut store = Store {
            dir: tmp.0.clone(),
            key: Arc::new(account.local_key(11)),
            revision: access.revision(),
            generations: Default::default(),
            access: access.clone(),
        };
        let name = "shortcuts.json";
        let command = "Summarize a daily report";
        store.save(name, &command).unwrap();
        assert_eq!(
            store.read::<String>(name).unwrap().as_deref(),
            Some(command)
        );
        let path = tmp.0.join(name);
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes
            .windows(command.len())
            .any(|w| w == command.as_bytes()));
        std::fs::rename(&path, tmp.0.join("tasks.json")).unwrap();
        assert!(store.read::<String>("tasks.json").is_err());
        std::fs::rename(tmp.0.join("tasks.json"), &path).unwrap();
        store.key = Arc::new(account.local_key(12));
        assert!(store.read::<String>(name).is_err());
        access.change_saved();
        assert!(store.save(name, &"stale").is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}
