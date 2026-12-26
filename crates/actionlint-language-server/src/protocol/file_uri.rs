use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr;

use lsp_types::Uri;

const FILE_URI_PREFIX: &str = "file://";
const LOCAL_HOST: &str = "localhost";
const WINDOWS_SEPARATOR: char = '\\';
const UNIVERSAL_NAMING_CONVENTION_PREFIX: &str = r"\\";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileUriProblem {
    NotAFileUri,
    NamesAnotherHost,
    InvalidPercentEncoding,
    PathIsNotUtf8,
    PathIsNotAbsolute,
}

/// How the host of the server writes the absolute path of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathConvention {
    Posix,
    Windows,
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

fn drive_letter_and_rest(path: &str) -> Option<(char, &str)> {
    let mut characters = path.chars();
    let letter = characters.next().filter(char::is_ascii_alphabetic)?;
    let rest = characters.as_str().strip_prefix(':')?;
    let starts_at_the_drive_root =
        rest.is_empty() || rest.starts_with('/') || rest.starts_with(WINDOWS_SEPARATOR);
    starts_at_the_drive_root.then_some((letter, rest))
}

fn windows_path_text(host: &str, decoded_path: &str) -> Result<String, FileUriProblem> {
    if host.is_empty() {
        let (letter, rest) = decoded_path
            .strip_prefix('/')
            .and_then(drive_letter_and_rest)
            .ok_or(FileUriProblem::PathIsNotAbsolute)?;
        let rest = if rest.is_empty() { "/" } else { rest };
        return Ok(format!("{letter}:{}", rest.replace('/', "\\")));
    }
    let names_a_share = decoded_path
        .strip_prefix('/')
        .and_then(|share_and_rest| share_and_rest.split('/').next())
        .is_some_and(|share| !share.is_empty());
    if !names_a_share {
        return Err(FileUriProblem::PathIsNotAbsolute);
    }
    Ok(format!(
        "{UNIVERSAL_NAMING_CONVENTION_PREFIX}{host}{}",
        decoded_path.replace('/', "\\")
    ))
}

fn path_text_of_file_uri(uri: &str, convention: PathConvention) -> Result<String, FileUriProblem> {
    let after_scheme = uri
        .strip_prefix(FILE_URI_PREFIX)
        .ok_or(FileUriProblem::NotAFileUri)?;
    let path_start = after_scheme.find('/').unwrap_or(after_scheme.len());
    let (host, encoded_path) = after_scheme.split_at(path_start);
    let host = if host == LOCAL_HOST { "" } else { host };
    let encoded_path = encoded_path
        .split(['?', '#'])
        .next()
        .unwrap_or(encoded_path);
    let decoded_path = percent_decoded(encoded_path)?;
    match convention {
        PathConvention::Posix if !host.is_empty() => Err(FileUriProblem::NamesAnotherHost),
        PathConvention::Posix if decoded_path.starts_with('/') => Ok(decoded_path),
        PathConvention::Posix => Err(FileUriProblem::PathIsNotAbsolute),
        PathConvention::Windows => windows_path_text(host, &decoded_path),
    }
}

pub fn path_of_file_uri(uri: &Uri, convention: PathConvention) -> Result<PathBuf, FileUriProblem> {
    path_text_of_file_uri(uri.as_str(), convention).map(PathBuf::from)
}

fn is_unreserved_or_separator(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte)
}

fn push_percent_encoded(uri: &mut String, text: &str) {
    for byte in text.bytes() {
        if is_unreserved_or_separator(byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
}

fn windows_file_uri_text(path: &str) -> Option<String> {
    let mut uri = String::from(FILE_URI_PREFIX);
    if let Some(host_and_rest) = path.strip_prefix(UNIVERSAL_NAMING_CONVENTION_PREFIX) {
        let (host, share_and_rest) = host_and_rest.split_once(WINDOWS_SEPARATOR)?;
        let share = share_and_rest.split(WINDOWS_SEPARATOR).next()?;
        if host.is_empty() || share.is_empty() {
            return None;
        }
        push_percent_encoded(&mut uri, host);
        uri.push('/');
        push_percent_encoded(&mut uri, &share_and_rest.replace(WINDOWS_SEPARATOR, "/"));
        return Some(uri);
    }
    let (letter, rest) = drive_letter_and_rest(path)?;
    let rest = if rest.is_empty() { "/" } else { rest };
    uri.push('/');
    uri.push(letter);
    uri.push(':');
    push_percent_encoded(&mut uri, &rest.replace(WINDOWS_SEPARATOR, "/"));
    Some(uri)
}

fn file_uri_text_of_path(path: &str, convention: PathConvention) -> Option<String> {
    match convention {
        PathConvention::Posix => path.starts_with('/').then(|| {
            let mut uri = String::from(FILE_URI_PREFIX);
            push_percent_encoded(&mut uri, path);
            uri
        }),
        PathConvention::Windows => windows_file_uri_text(path),
    }
}

pub fn file_uri_of_path(path: &Path, convention: PathConvention) -> Option<Uri> {
    let text = file_uri_text_of_path(path.to_str()?, convention)?;
    Uri::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(text: &str) -> Uri {
        Uri::from_str(text).unwrap()
    }

    fn posix(uri: &str) -> Result<String, FileUriProblem> {
        path_text_of_file_uri(uri, PathConvention::Posix)
    }

    fn windows(uri: &str) -> Result<String, FileUriProblem> {
        path_text_of_file_uri(uri, PathConvention::Windows)
    }

    #[test]
    fn file_uris_decode_to_absolute_paths() {
        similar_asserts::assert_eq!(
            actual: posix("file:///repository/.github/workflows/ci.yml"),
            expected: Ok("/repository/.github/workflows/ci.yml".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: posix("file://localhost/a%20b/%C3%A9.yml"),
            expected: Ok("/a b/é.yml".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: posix("file:///a/b.yml?query#fragment"),
            expected: Ok("/a/b.yml".to_owned())
        );
    }

    #[test]
    fn other_schemes_hosts_and_encodings_are_problems() {
        similar_asserts::assert_eq!(
            actual: posix("untitled:Untitled-1"),
            expected: Err(FileUriProblem::NotAFileUri)
        );
        similar_asserts::assert_eq!(
            actual: posix("file://server/share/a.yml"),
            expected: Err(FileUriProblem::NamesAnotherHost)
        );
        similar_asserts::assert_eq!(
            actual: percent_decoded("/a%2"),
            expected: Err(FileUriProblem::InvalidPercentEncoding)
        );
        similar_asserts::assert_eq!(
            actual: percent_decoded("/a%zz"),
            expected: Err(FileUriProblem::InvalidPercentEncoding)
        );
        similar_asserts::assert_eq!(actual: posix("file:///a%FF"), expected: Err(FileUriProblem::PathIsNotUtf8));
        similar_asserts::assert_eq!(
            actual: posix("file://localhost"),
            expected: Err(FileUriProblem::PathIsNotAbsolute)
        );
    }

    #[test]
    fn windows_drive_uris_decode_to_drive_paths() {
        similar_asserts::assert_eq!(
            actual: windows("file:///C:/repository/.github/workflows/ci.yml"),
            expected: Ok(r"C:\repository\.github\workflows\ci.yml".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: windows("file:///c%3A/a%20b/%C3%A9.yml"),
            expected: Ok(r"c:\a b\é.yml".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: windows("file://localhost/D:/a.yml"),
            expected: Ok(r"D:\a.yml".to_owned())
        );
        similar_asserts::assert_eq!(actual: windows("file:///C:"), expected: Ok(r"C:\".to_owned()));
        similar_asserts::assert_eq!(actual: windows("file:///C:/"), expected: Ok(r"C:\".to_owned()));
        similar_asserts::assert_eq!(
            actual: windows("file:///repository/a.yml"),
            expected: Err(FileUriProblem::PathIsNotAbsolute)
        );
        similar_asserts::assert_eq!(
            actual: windows("file:///C:relative.yml"),
            expected: Err(FileUriProblem::PathIsNotAbsolute)
        );
        similar_asserts::assert_eq!(
            actual: windows("file:///1:/a.yml"),
            expected: Err(FileUriProblem::PathIsNotAbsolute)
        );
        similar_asserts::assert_eq!(actual: windows("file://"), expected: Err(FileUriProblem::PathIsNotAbsolute));
    }

    #[test]
    fn windows_host_uris_decode_to_universal_naming_convention_paths() {
        similar_asserts::assert_eq!(
            actual: windows("file://server/share/a%20b.yml"),
            expected: Ok(r"\\server\share\a b.yml".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: windows("file://server/share"),
            expected: Ok(r"\\server\share".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: windows("file://server"),
            expected: Err(FileUriProblem::PathIsNotAbsolute)
        );
        similar_asserts::assert_eq!(
            actual: windows("file://server/"),
            expected: Err(FileUriProblem::PathIsNotAbsolute)
        );
    }

    #[test]
    fn posix_paths_encode_every_byte_outside_the_unreserved_set() {
        let encoded = file_uri_text_of_path("/a b/é+c.yml", PathConvention::Posix);
        similar_asserts::assert_eq!(actual: encoded.as_deref(), expected: Some("file:///a%20b/%C3%A9%2Bc.yml"));
        similar_asserts::assert_eq!(
            actual: posix("file:///a%20b/%C3%A9%2Bc.yml"),
            expected: Ok("/a b/é+c.yml".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: file_uri_text_of_path("relative/a.yml", PathConvention::Posix),
            expected: None
        );
        similar_asserts::assert_eq!(
            actual: file_uri_text_of_path(r"C:\a.yml", PathConvention::Posix),
            expected: None
        );
    }

    #[test]
    fn windows_paths_encode_to_drive_and_host_uris_and_back() {
        let round_trips = [
            (r"C:\repository\a b.yml", "file:///C:/repository/a%20b.yml"),
            (r"C:\", "file:///C:/"),
            ("d:/forward/slashes.yml", "file:///d:/forward/slashes.yml"),
            (r"\\server\share\é.yml", "file://server/share/%C3%A9.yml"),
        ];
        for (path, expected_uri) in round_trips {
            let encoded = file_uri_text_of_path(path, PathConvention::Windows);
            similar_asserts::assert_eq!(actual: encoded.as_deref(), expected: Some(expected_uri), "{path}");
            similar_asserts::assert_eq!(
                actual: windows(expected_uri),
                expected: Ok(path.replace('/', "\\")),
                "{expected_uri}"
            );
        }
        for path in [
            r"relative\a.yml",
            r"\rooted\without\drive.yml",
            r"C:relative.yml",
            r"\\server",
            r"\\server\",
            r"\\\share\a.yml",
        ] {
            similar_asserts::assert_eq!(
                actual: file_uri_text_of_path(path, PathConvention::Windows),
                expected: None,
                "{path}"
            );
        }
    }

    #[test]
    fn a_path_and_its_uri_convert_in_the_convention_of_the_caller() {
        for (path, convention) in [
            ("/a b.yml", PathConvention::Posix),
            (r"C:\a b.yml", PathConvention::Windows),
        ] {
            let encoded = file_uri_of_path(Path::new(path), convention).unwrap();
            similar_asserts::assert_eq!(
                actual: path_of_file_uri(&encoded, convention),
                expected: Ok(PathBuf::from(path))
            );
            similar_asserts::assert_eq!(
                actual: path_of_file_uri(&uri("untitled:Untitled-1"), convention),
                expected: Err(FileUriProblem::NotAFileUri)
            );
        }
    }
}
