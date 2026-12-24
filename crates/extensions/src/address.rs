//! From what the user typed to the address of a registry file.

use url::Url;

use crate::ExtensionError;

/// File looked for when a GitHub address names a repo or folder, not a file.
const REGISTRY_FILE: &str = "registry.json";
const RAW_HOST: &str = "raw.githubusercontent.com";

/// The one address a repo is fetched from and remembered by.
///
/// Accepts a GitHub repo, folder or file page, or a direct link to a registry
/// anywhere else. `https://` may be left out. The different ways to write the
/// same GitHub file give the same result, so a repo cannot be added twice by
/// accident.
pub fn registry_url(input: &str) -> Result<Url, ExtensionError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(ExtensionError::BadAddress);
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let mut url = Url::parse(&with_scheme).map_err(|_| ExtensionError::BadAddress)?;
    check_https(&url)?;
    url.set_fragment(None);

    let parts: Vec<&str> = url
        .path_segments()
        .map(|p| p.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    match url.host_str() {
        Some("github.com" | "www.github.com") => github(&parts),
        Some(RAW_HOST) => match parts.as_slice() {
            [owner, repo, rest @ ..] if rest.len() >= 2 => raw(owner, repo, rest),
            _ => Err(ExtensionError::NotARepo),
        },
        _ => Ok(url),
    }
}

/// HTTPS, with a host and without a user name or password in it.
pub(crate) fn check_https(url: &Url) -> Result<(), ExtensionError> {
    if url.scheme() != "https" {
        return Err(ExtensionError::NotHttps);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ExtensionError::BadAddress);
    }
    Ok(())
}

fn github(parts: &[&str]) -> Result<Url, ExtensionError> {
    let [owner, repo, rest @ ..] = parts else {
        return Err(ExtensionError::NotARepo);
    };
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    match rest {
        // HEAD is the default branch, whatever it is called.
        [] => raw(owner, repo, &["HEAD", REGISTRY_FILE]),
        ["blob" | "raw", file @ ..] if file.len() >= 2 => raw(owner, repo, file),
        ["tree", folder @ ..] if !folder.is_empty() => {
            raw(owner, repo, &[folder, &[REGISTRY_FILE]].concat())
        }
        _ => Err(ExtensionError::NotARepo),
    }
}

/// `path` starts with the branch, tag or commit.
fn raw(owner: &str, repo: &str, path: &[&str]) -> Result<Url, ExtensionError> {
    let path = match path {
        ["refs", "heads" | "tags", rest @ ..] if rest.len() >= 2 => rest,
        _ => path,
    };
    Url::parse(&format!(
        "https://{RAW_HOST}/{owner}/{repo}/{}",
        path.join("/")
    ))
    .map_err(|_| ExtensionError::BadAddress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_addresses_become_one_raw_file() {
        let base = "https://raw.githubusercontent.com/me/my-repo";
        for (input, file) in [
            ("https://github.com/me/my-repo", "HEAD/registry.json"),
            (" github.com/me/my-repo/ ", "HEAD/registry.json"),
            (
                "https://www.github.com/me/my-repo.git",
                "HEAD/registry.json",
            ),
            (
                "https://github.com/me/my-repo?tab=readme#x",
                "HEAD/registry.json",
            ),
            (
                "https://github.com/me/my-repo/tree/dev",
                "dev/registry.json",
            ),
            (
                "https://github.com/me/my-repo/tree/dev/a/b",
                "dev/a/b/registry.json",
            ),
            (
                "https://github.com/me/my-repo/blob/main/r.json",
                "main/r.json",
            ),
            (
                "https://github.com/me/my-repo/raw/main/r.json",
                "main/r.json",
            ),
            (
                "https://github.com/me/my-repo/raw/refs/heads/main/r.json",
                "main/r.json",
            ),
            (
                "https://raw.githubusercontent.com/me/my-repo/main/r.json",
                "main/r.json",
            ),
            (
                "https://raw.githubusercontent.com/me/my-repo/refs/heads/main/r.json",
                "main/r.json",
            ),
        ] {
            assert_eq!(
                registry_url(input).map(String::from),
                Ok(format!("{base}/{file}")),
                "{input}"
            );
        }
    }

    #[test]
    fn other_hosts_are_used_as_typed() {
        assert_eq!(
            registry_url("example.org/r.json?key=1#top")
                .unwrap()
                .as_str(),
            "https://example.org/r.json?key=1"
        );
    }

    #[test]
    fn anything_else_is_refused() {
        use ExtensionError::*;
        for (input, error) in [
            ("", BadAddress),
            ("   ", BadAddress),
            ("https://", BadAddress),
            ("not a url", BadAddress),
            ("https://me:secret@example.org/r.json", BadAddress),
            ("http://example.org/r.json", NotHttps),
            ("file:///C:/r.json", NotHttps),
            ("https://github.com/me", NotARepo),
            ("https://github.com/me/repo/issues", NotARepo),
            ("https://github.com/me/repo/blob/main", NotARepo),
            ("https://raw.githubusercontent.com/me/repo", NotARepo),
        ] {
            assert_eq!(registry_url(input), Err(error), "{input}");
        }
    }
}
