//! The folders a game's search may open: the player's own, the game's library and its Proton
//! prefix. A link or a list entry that leads anywhere else is not followed.

use std::cell::{Cell, RefCell};
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// Letters and digits a pattern gives, outside its wildcards, before it may match the entries of a
/// folder many programs share.
const NAMED: usize = 3;

/// What one search may cost, counted in tries of a pattern's character against a name's; past it
/// the search stops where it is.
const WORK: usize = 50_000_000;

/// What one entry of a folder, or one rule of the list, costs of it.
pub const ENTRY: usize = 100;

/// Where a search may go, links resolved, and how much it may still do.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reach {
    left: Cell<usize>,
    missed: Cell<bool>,
    linked: RefCell<Vec<PathBuf>>,
    places: Vec<PathBuf>,
    shared: Vec<PathBuf>,
    all_accounts: Option<PathBuf>,
    accounts: Vec<PathBuf>,
    signed_in: Option<PathBuf>,
    install: Option<PathBuf>,
}

fn resolved(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .filter_map(|path| fs::canonicalize(path).ok())
        .collect()
}

fn accounts_in(folder: &Path) -> Vec<PathBuf> {
    let found: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    resolved(&found)
}

pub fn is_link(path: &Path) -> bool {
    // With a `/` at its end, a path to a link is read as what the link leads to.
    let path = path.components().as_path();
    fs::symlink_metadata(path).is_ok_and(|info| info.is_symlink())
}

/// Where a link leads, from `top`; None when it leads out of it.
pub fn inside(link: &Path, top: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(link).ok()?;
    real.strip_prefix(top).ok().map(Path::to_path_buf)
}

fn is_absence(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidFilename
    )
}

impl Reach {
    /// `places` may be searched; `shared` ones among them hold other programs' files too, and
    /// `install` is the game's own folder.
    pub fn new(places: &[PathBuf], shared: &[PathBuf], install: Option<&Path>) -> Reach {
        Reach {
            left: Cell::new(WORK),
            places: resolved(places),
            shared: resolved(shared),
            install: install.and_then(|path| fs::canonicalize(path).ok()),
            ..Reach::default()
        }
    }

    /// `folder` holds one folder for each of Steam's accounts, with one inside for each game. With
    /// the account signed in known, the others are out of reach.
    pub fn with_accounts(mut self, folder: &Path, signed_in: Option<&str>) -> Reach {
        self.accounts = accounts_in(folder);
        let own = signed_in.map(|name| folder.join(name));
        self.signed_in = own.map(|own| fs::canonicalize(&own).unwrap_or(own));
        self.all_accounts = fs::canonicalize(folder).ok();
        self.shared.extend(self.all_accounts.clone());
        self.shared.extend(self.accounts.iter().cloned());
        self
    }

    /// Takes `cost` from what the search may still do; false once it is spent.
    pub fn spend(&self, cost: usize) -> bool {
        self.left.set(self.left.get().saturating_sub(cost));
        !self.is_spent()
    }

    pub fn is_spent(&self) -> bool {
        self.left.get() == 0
    }

    /// Notes something the search found and did not look at.
    pub fn miss(&self) {
        self.missed.set(true);
    }

    /// Whether the search looked at everything it was asked to.
    pub fn is_whole(&self) -> bool {
        !self.is_spent() && !self.missed.get()
    }

    /// What the disk answered; a failure is noted, unless it says that nothing is there.
    pub fn read<T>(&self, answer: io::Result<T>) -> Option<T> {
        if answer.as_ref().is_err_and(|error| !is_absence(error)) {
            self.miss();
        }
        answer.ok()
    }

    fn holds(&self, path: &Path) -> bool {
        self.places.iter().any(|place| path.starts_with(place))
    }

    fn is_of_another_account(&self, real: &Path) -> bool {
        let Some(own) = self.signed_in.as_ref().filter(|own| !real.starts_with(own)) else {
            return false;
        };
        let mut others = self.accounts.iter().filter(|account| *account != own);
        others.any(|account| real.starts_with(account))
    }

    // Whether a path goes by another account's folder, and not by a link out of the own one.
    fn names_another_account(&self, path: &Path) -> bool {
        let holds = |folder: &Option<PathBuf>| folder.as_ref().is_some_and(|f| path.starts_with(f));
        holds(&self.all_accounts) && !holds(&self.signed_in)
    }

    // The path with its links resolved; None when it does not exist, is outside every place or is
    // another account's; that is noted when a link of the game's led there and to what is `wanted`.
    fn resolve(&self, path: &Path, wanted: fn(&Metadata) -> bool) -> Option<PathBuf> {
        let real = self.read(fs::canonicalize(path))?;
        let refused = self.is_of_another_account(&real);
        if !refused && self.holds(&real) {
            return Some(real);
        }
        let by_link = self.holds(path) && !(refused && self.names_another_account(path));
        if by_link
            && self
                .read(fs::metadata(&real))
                .is_some_and(|info| wanted(&info))
        {
            self.miss();
        }
        None
    }

    /// The path with its links resolved; None when it does not exist or is outside every place. A
    /// socket or a device is no save, so a link to one outside misses nothing.
    pub fn real(&self, path: &Path) -> Option<PathBuf> {
        self.resolve(path, |info| info.is_file() || info.is_dir())
    }

    /// The folder a rule starts in, which may be a shared one; None as in `folder`.
    pub fn start(&self, path: &Path) -> Option<PathBuf> {
        self.resolve(path, Metadata::is_dir)
            .filter(|real| real.is_dir())
    }

    /// The folder a path leads to; None for a file or for one outside every place.
    pub fn folder(&self, path: &Path) -> Option<PathBuf> {
        let real = self.start(path)?;
        if is_link(path) && self.is_shared(&real) {
            self.linked.borrow_mut().push(real.clone());
        }
        Some(real)
    }

    /// Whether an entry of a folder already in reach stays in it: only a link may leave.
    pub fn keeps(&self, entry: &Path) -> bool {
        !is_link(entry) || self.real(entry).is_some()
    }

    /// Whether a folder in reach holds more than the game: a shared one, or one above it.
    pub fn is_shared(&self, folder: &Path) -> bool {
        let above_install = |install: &PathBuf| install != folder && install.starts_with(folder);
        self.shared.iter().any(|shared| shared.starts_with(folder))
            || self.install.as_ref().is_some_and(above_install)
    }

    /// Whether a folder may be taken whole.
    pub fn may_take(&self, folder: &Path) -> bool {
        self.allowed(folder, !self.is_shared(folder))
    }

    /// Whether a pattern of names may be matched in this folder: in a shared one, only a pattern
    /// that says enough of the name. Any account may be gone through, one name deep; inside one, a
    /// game's folder is named in full.
    pub fn may_match(&self, folder: &Path, pattern: &str) -> bool {
        self.allowed(folder, self.names_enough(folder, pattern))
    }

    // A path that names a shared folder is refused and nothing is missed; one that says a game's
    // folder and gets to a shared one by a link is.
    fn allowed(&self, folder: &Path, allowed: bool) -> bool {
        let linked = self.linked.borrow();
        if !allowed && linked.iter().any(|shared| folder.starts_with(shared)) {
            self.miss();
        }
        allowed
    }

    fn names_enough(&self, folder: &Path, pattern: &str) -> bool {
        if self.accounts.iter().any(|account| account == folder) {
            return false;
        }
        if self.all_accounts.as_deref() == Some(folder) {
            return pattern != "**";
        }
        is_named(pattern) || !self.is_shared(folder)
    }
}

fn is_named(pattern: &str) -> bool {
    let mut pieces = pattern.split('[');
    let start = pieces.next().unwrap_or("");
    let after_sets = pieces.filter_map(|piece| piece.split_once(']').map(|(_, rest)| rest));
    std::iter::once(start)
        .chain(after_sets)
        .flat_map(str::chars)
        .filter(|c| c.is_alphanumeric())
        .count()
        >= NAMED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_says_enough_of_a_name_or_not() {
        let named = ["My Game *", "com.maker.game*", "*.sav", "[[]x]abc*"];
        let open = ["*", "**", "??", "*.*", "[a-z]*", "a*", "[abc][abc]*"];
        assert!(named.iter().all(|p| is_named(p)));
        assert!(!open.iter().any(|p| is_named(p)));
    }
}
