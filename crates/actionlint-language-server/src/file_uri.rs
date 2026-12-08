use std::path::{Path, PathBuf};
use std::str::FromStr;

use lsp_types::Uri;

const FILE_URI_PREFIX: &str = "file://";
const LOCAL_HOST: &str = "localhost";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileUriProblem {
    NotAFileUri,
    NamesAnotherHost,
    InvalidPercentEncoding,
    PathIsNotUtf8,
    PathIsNotAbsolute,
}

fn hexadecimal_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

fn percent_decoded(text: &str) -> Result<String, FileUriProblem> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'%' {
            let high = bytes.get(index + 1).copied().and_then(hexadecimal_value);
            let low = bytes.get(index + 2).copied().and_then(hexadecimal_value);
            let (Some(high), Some(low)) = (high, low) else {
                return Err(FileUriProblem::InvalidPercentEncoding);
            };
            decoded.push(high * 16 + low);
            index += 3;
        } else {
            decoded.push(byte);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| FileUriProblem::PathIsNotUtf8)
}

pub fn path_of_file_uri(uri: &Uri) -> Result<PathBuf, FileUriProblem> {
    let after_scheme = uri
        .as_str()
        .strip_prefix(FILE_URI_PREFIX)
        .ok_or(FileUriProblem::NotAFileUri)?;
    let path_start = after_scheme.find('/').unwrap_or(after_scheme.len());
    let (host, encoded_path) = after_scheme.split_at(path_start);
    if !host.is_empty() && host != LOCAL_HOST {
        return Err(FileUriProblem::NamesAnotherHost);
    }
    let encoded_path = encoded_path
        .split(['?', '#'])
        .next()
        .unwrap_or(encoded_path);
    let path = PathBuf::from(percent_decoded(encoded_path)?);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(FileUriProblem::PathIsNotAbsolute)
    }
}

fn is_unreserved_or_separator(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte)
}

pub fn file_uri_of_path(path: &Path) -> Option<Uri> {
    let mut text = String::from(FILE_URI_PREFIX);
    for byte in path.to_str()?.bytes() {
        if is_unreserved_or_separator(byte) {
            text.push(char::from(byte));
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    Uri::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(text: &str) -> Uri {
        Uri::from_str(text).unwrap()
    }

    #[test]
    fn file_uris_decode_to_absolute_paths() {
        assert_eq!(
            path_of_file_uri(&uri("file:///repository/.github/workflows/ci.yml")),
            Ok(PathBuf::from("/repository/.github/workflows/ci.yml"))
        );
        assert_eq!(
            path_of_file_uri(&uri("file://localhost/a%20b/%C3%A9.yml")),
            Ok(PathBuf::from("/a b/é.yml"))
        );
        assert_eq!(
            path_of_file_uri(&uri("file:///a/b.yml?query#fragment")),
            Ok(PathBuf::from("/a/b.yml"))
        );
    }

    #[test]
    fn other_schemes_hosts_and_encodings_are_problems() {
        assert_eq!(
            path_of_file_uri(&uri("untitled:Untitled-1")),
            Err(FileUriProblem::NotAFileUri)
        );
        assert_eq!(
            path_of_file_uri(&uri("file://server/share/a.yml")),
            Err(FileUriProblem::NamesAnotherHost)
        );
        assert_eq!(
            percent_decoded("/a%2"),
            Err(FileUriProblem::InvalidPercentEncoding)
        );
        assert_eq!(
            percent_decoded("/a%zz"),
            Err(FileUriProblem::InvalidPercentEncoding)
        );
        assert_eq!(
            path_of_file_uri(&uri("file:///a%FF")),
            Err(FileUriProblem::PathIsNotUtf8)
        );
        assert_eq!(
            path_of_file_uri(&uri("file://localhost")),
            Err(FileUriProblem::PathIsNotAbsolute)
        );
    }

    #[test]
    fn paths_encode_every_byte_outside_the_unreserved_set() {
        let encoded = file_uri_of_path(Path::new("/a b/é+c.yml")).unwrap();
        assert_eq!(encoded.as_str(), "file:///a%20b/%C3%A9%2Bc.yml");
        assert_eq!(
            path_of_file_uri(&encoded),
            Ok(PathBuf::from("/a b/é+c.yml"))
        );
    }
}
