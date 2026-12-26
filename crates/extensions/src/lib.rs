//! Extension repos and packages (`docs/design-v1.3.0.md` §5).
//!
//! Everything read here was written by a stranger, so each step refuses what it
//! does not recognise: [`registry_url`] turns what the user typed into one HTTPS
//! address, [`Registry::parse`] reads the list found there, and [`Package::open`]
//! checks a downloaded `.iwx` before any of it is stored or run. [`sandbox`] runs
//! the script, and [`net`] is the only way out for both.
//! [`runner`] asks installed extensions and checks their answers.
//! [`downloads`] saves songs to disk and adds them to the library.
//! `mornye` translates repos and packages made for Mornye before those checks.
//! [`store`] keeps repos and installed extensions in the library database.
//!
//! A matching SHA-256 proves the file is the one the registry names. It says
//! nothing about whether its author can be trusted.

mod address;
pub mod downloads;
mod fmp4;
mod manifest;
mod mornye;
mod names;
pub mod net;
mod package;
mod place;
mod registry;
pub mod runner;
pub mod sandbox;
mod secret;
pub mod signed_session;
pub mod store;
#[cfg(test)]
mod testing;
mod webm;

pub use address::registry_url;
pub use manifest::{DomainPattern, Manifest, Setting, SettingKind, API_VERSION};
pub use names::{DisplayName, ExtensionId, SettingKey};
pub use package::{Package, MAX_PACKAGE_BYTES};
pub use registry::{Registry, RegistryEntry, MAX_REGISTRY_BYTES};

pub use semver::Version;
pub use url::Url;

/// Why a repo or package was refused. The messages are shown to the user.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ExtensionError {
    #[error("That is not a valid web address.")]
    BadAddress,
    #[error("Only https:// addresses can be added.")]
    NotHttps,
    #[error("That GitHub address does not point to a repo or a file.")]
    NotARepo,
    #[error("This is not an Iwaks or Mornye repo. Repos made for other apps do not work here.")]
    NotIwaksRegistry,
    #[error("This needs a newer version of Iwaks.")]
    NeedsNewerIwaks,
    #[error("The repo's list has a mistake in it: {0}.")]
    BadRegistry(String),
    #[error("The download does not match the repo's checksum, so it was not installed.")]
    WrongChecksum,
    #[error("The extension package has a problem: {0}.")]
    BadPackage(String),
    #[error("Could not download it: {0}.")]
    Download(String),
    #[error("This extension is not available any more.")]
    NotFound,
    #[error(
        "An extension with the same id is installed from another repo. Remove that one first."
    )]
    FromAnotherRepo,
    #[error("That value does not fit this setting.")]
    BadSetting,
    #[error("Iwaks could not save the change: {0}.")]
    Storage(String),
}
