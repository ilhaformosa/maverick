#![no_main]

// Keep the detailed and private readers in agreement on version, numeric
// syntax and unknown fields. Only synthetic settings enter this fixture.
use libfuzzer_sys::fuzz_target;
use maverick_core::{ClientConfig, SecretString};

fuzz_target!(|data: &[u8]| {
    let kind = data.first().copied().unwrap_or(0);
    let millis = u32::from(u16::from_le_bytes([
        data.get(1).copied().unwrap_or(0),
        data.get(2).copied().unwrap_or(0),
    ])) + 1;
    let number = match kind % 8 {
        0 => millis.to_string(),
        1 => format!("+{millis}"),
        2 => format!("0x{millis:x}"),
        3 => format!("\"{millis}\""),
        4 => format!("{millis}.0"),
        5 => format!("-{millis}"),
        6 => "18446744073709551616".to_string(),
        _ => "05000".to_string(),
    };
    let extra = match (kind / 8) % 4 {
        0 => "",
        1 => "version: 1\n",
        2 => "  connect_timeout_ms: 10\n",
        _ => "  connect_timout_ms: 10\n",
    };
    let id_len = usize::from(data.get(3).copied().unwrap_or(0) % 32) + 1;
    let id = "u".repeat(id_len);
    // The parser needs a well-formed placeholder. No connections are opened.
    let marker = format!("{}{}", SecretString::PREFIX, "A".repeat(43));
    let input = format!(
        "version: 1\nlocal:\n  socks5:\n    listen: '127.0.0.1:0'\n\
         server:\n  address: 'example.invalid:443'\n  server_name: example.invalid\n  tunnel_path: /local\n  credential_id: '{id}'\n  secret: '{marker}'\n\
         advanced:\n  connect_timeout_ms: {number}\n{extra}"
    );
    let detailed = ClientConfig::from_yaml_str(&input);
    let private = ClientConfig::from_yaml_private(&input);
    let accepted = kind % 8 < 4 && extra.is_empty();
    assert_eq!(detailed.is_ok(), accepted);
    assert_eq!(private.is_ok(), accepted);
    if let (Ok(a), Ok(b)) = (detailed, private) {
        assert_eq!(a.advanced.connect_timeout_ms, u64::from(millis));
        assert_eq!(a.advanced.connect_timeout_ms, b.advanced.connect_timeout_ms);
        assert_eq!(b.server.credential_id, id);
        assert!(a.server.secret == b.server.secret);
    }
});
