//! Selvsignert sertifikat for LAN-IP, QR-kode og valg av IP-adresse.

use std::{
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, SanType};
use time::{Duration, OffsetDateTime};

/// Første private IPv4-adresse som ikke er loopback. Foretrekker vanlige wifi-/ethernet-navn.
pub fn pick_lan_ip() -> Option<IpAddr> {
    let ifs = local_ip_address::list_afinet_netifas().ok()?;
    let private = |ip: &IpAddr| match ip {
        IpAddr::V4(v4) => v4.is_private() && !v4.is_loopback(),
        _ => false,
    };
    let candidates: Vec<_> = ifs.iter().filter(|(_, ip)| private(ip)).collect();
    for (name, ip) in &candidates {
        if name.starts_with("en") || name.starts_with("wl") || name.starts_with("eth") {
            return Some(*ip);
        }
    }
    candidates.first().map(|(_, ip)| *ip)
}

/// Lager (eller gjenbruker) cert.pem og key.pem i `dir`. Gjenbruker bare hvis IP-en er den samme.
pub fn ensure_self_signed(dir: &Path, ip: IpAddr, regenerate: bool) -> Result<(PathBuf, PathBuf)> {
    fs::create_dir_all(dir).with_context(|| format!("kunne ikke lage {}", dir.display()))?;
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    let ip_path = dir.join("ip.txt");

    let same_ip = fs::read_to_string(&ip_path).map(|s| s.trim() == ip.to_string()).unwrap_or(false);
    if !regenerate && same_ip && cert_path.exists() && key_path.exists() {
        eprintln!("Gjenbruker selvsignert sertifikat for {ip} i {}", dir.display());
        return Ok((cert_path, key_path));
    }

    let mut params = CertificateParams::default();
    params.subject_alt_names = vec![
        SanType::IpAddress(ip),
        SanType::IpAddress("127.0.0.1".parse().unwrap()),
        SanType::DnsName("localhost".try_into()?),
    ];
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, "SalmeStar fase 0");
    dn.push(DnType::OrganizationName, "SalmeStar");
    params.distinguished_name = dn;
    // Apple godtar bare ganske kort levetid på tjenersertifikat; ett år holder for testen.
    params.not_before = OffsetDateTime::now_utc() - Duration::days(1);
    params.not_after = OffsetDateTime::now_utc() + Duration::days(365);

    let key = KeyPair::generate()?;
    let cert = params.self_signed(&key)?;
    fs::write(&cert_path, cert.pem())?;
    fs::write(&key_path, key.serialize_pem())?;
    fs::write(&ip_path, ip.to_string())?;
    eprintln!("Lagde nytt selvsignert sertifikat for {ip} i {}", dir.display());
    Ok((cert_path, key_path))
}

/// QR-kode som tekst for terminalen (to rader per blokk).
pub fn qr_text(url: &str) -> String {
    use qrcode::{render::unicode, EcLevel, QrCode};
    match QrCode::with_error_correction_level(url.as_bytes(), EcLevel::M) {
        Ok(code) => code
            .render::<unicode::Dense1x2>()
            .dark_color(unicode::Dense1x2::Light)
            .light_color(unicode::Dense1x2::Dark)
            .quiet_zone(true)
            .build(),
        Err(e) => format!("(kunne ikke lage QR-kode: {e})"),
    }
}
