//! The keys the project signs with (D353): what is given out as its own, a release or its list of packages, is taken only where one of them signed it.

/// Their public halves.
pub const KEYS: &str = include_str!("update-keys.txt");

/// Whether one of `keys` signed `text`.
pub fn vouched(text: &[u8], signature: &[u8], keys: &[Vec<u8>]) -> bool {
    keys.iter().any(|key| ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(text, signature).is_ok())
}

/// The keys in `text`: a line each, 64 hexadecimal digits, with `#` before a comment. A line that is none is no key: a test holds that there are none
/// in `update-keys.txt`.
pub fn keys(text: &str) -> Vec<Vec<u8>> {
    let key = |line: &str| {
        let digits = line.split('#').next().unwrap_or_default().trim();
        let byte = |i: usize| digits.get(i..i + 2).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|d| u8::from_str_radix(d, 16).ok());
        (digits.len() == 64).then(|| (0..32).map(|i| byte(2 * i)).collect::<Option<Vec<u8>>>()).flatten()
    };
    text.lines().filter_map(key).collect()
}
