//! Checks that a request really comes from Alexa, as the Alexa docs ask of an HTTPS endpoint:
//!
//! 1. `SignatureCertChainUrl` points at Amazon's certificate bucket, and only there.
//! 2. The certificate chain it names is valid now, is for `echo-api.amazon.com`, and ends
//!    at a root every browser trusts (Mozilla's list, from `webpki-roots`).
//! 3. `Signature-256` is that certificate's RSA-SHA256 signature of the exact request body.
//! 4. The request's timestamp is within 150 seconds of now.
//!
//! Anything this doesn't understand (another signature algorithm, an odd chain) is refused:
//! a request that can't be proven genuine is not one to act on.

use std::fmt;
use std::time::Duration;

use base64::Engine;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::DecodePublicKey;
use rsa::signature::Verifier;
use rsa::PublicKey;
use sha2::{Sha256, Sha384, Sha512};
use worker::Url;
use x509_cert::der::Encode;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, SubjectAltName};
use x509_cert::Certificate;

/// The one name Alexa's signing certificate carries.
const ECHO_API_HOST: &str = "echo-api.amazon.com";
/// How far a request's timestamp may be from now, which Alexa sets at 150 seconds.
pub const MAX_SKEW_SECS: i64 = 150;
/// A chain is a leaf, an intermediate or two, and a root. Longer is not Amazon's.
const MAX_CHAIN: usize = 6;

const SHA256_RSA: &str = "1.2.840.113549.1.1.11";
const SHA384_RSA: &str = "1.2.840.113549.1.1.12";
const SHA512_RSA: &str = "1.2.840.113549.1.1.13";

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    CertUrl,
    Chain(&'static str),
    Signature(&'static str),
    Timestamp,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CertUrl => f.write_str("SignatureCertChainUrl is not Amazon's"),
            Self::Chain(why) => write!(f, "certificate chain refused: {why}"),
            Self::Signature(why) => write!(f, "signature refused: {why}"),
            Self::Timestamp => f.write_str("timestamp is not recent"),
        }
    }
}

/// A root the chain may end at, in the form `webpki-roots` keeps it: the contents of its
/// subject name and of its public key info, without their outer SEQUENCE header.
pub struct Anchor<'a> {
    pub subject: &'a [u8],
    pub spki: &'a [u8],
}

/// The roots Mozilla trusts for TLS servers, which include Amazon's and Starfield's.
pub fn mozilla_roots() -> Vec<Anchor<'static>> {
    webpki_roots::TLS_SERVER_ROOTS
        .iter()
        .map(|a| Anchor {
            subject: a.subject.as_ref(),
            spki: a.subject_public_key_info.as_ref(),
        })
        .collect()
}

/// Whether `url` is where Amazon publishes its signing certificates: `https`, host
/// `s3.amazonaws.com`, port 443 if any, a path under `/echo.api/`, and nothing sneaky.
pub fn cert_chain_url_ok(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("s3.amazonaws.com"))
        && url.port().is_none_or(|p| p == 443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().starts_with("/echo.api/")
}

/// Whether `timestamp` (RFC 3339, as in the request) is within [`MAX_SKEW_SECS`] of `now`.
pub fn timestamp_fresh(timestamp: &str, now_unix: i64) -> bool {
    chrono::DateTime::parse_from_rfc3339(timestamp)
        .is_ok_and(|t| (now_unix - t.timestamp()).abs() <= MAX_SKEW_SECS)
}

/// A signing key whose certificate chain checked out, and until when to trust that.
pub struct SigningKey {
    key: PublicKey,
    /// Unix seconds: when the leaf certificate expires.
    pub valid_until: i64,
}

/// `body` was signed by this key: `signature_b64` is `Signature-256`.
pub fn verify_body(key: &SigningKey, signature_b64: &str, body: &[u8]) -> Result<(), Refused> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(signature_b64.trim())
        .map_err(|_| Refused::Signature("not base64"))?;
    let signature =
        Signature::try_from(bytes.as_slice()).map_err(|_| Refused::Signature("malformed"))?;
    VerifyingKey::<Sha256>::new(key.key.clone())
        .verify(body, &signature)
        .map_err(|_| Refused::Signature("does not match the body"))
}

/// Check the PEM `chain` (leaf first) at `now_unix`, against `anchors`.
pub fn verify_chain(pem: &[u8], now_unix: i64, anchors: &[Anchor]) -> Result<SigningKey, Refused> {
    let chain = Certificate::load_pem_chain(pem).map_err(|_| Refused::Chain("unreadable"))?;
    if chain.len() < 2 || chain.len() > MAX_CHAIN {
        return Err(Refused::Chain("unexpected length"));
    }
    for cert in &chain {
        if !valid_at(cert, now_unix) {
            return Err(Refused::Chain("a certificate is expired or not yet valid"));
        }
    }
    let leaf = &chain[0];
    if !names_echo_api(leaf) {
        return Err(Refused::Chain("not for echo-api.amazon.com"));
    }
    if is_ca(leaf) {
        return Err(Refused::Chain("the signing certificate is a CA"));
    }

    // Each certificate is signed by the next, which must be a CA; and somewhere up the
    // chain (or just past its end) is a root we trust.
    let mut trusted = false;
    for (i, cert) in chain.iter().enumerate() {
        if i > 0 && !is_ca(cert) {
            return Err(Refused::Chain("an issuer is not a CA"));
        }
        if i > 0 && anchored_by_key(cert, anchors) {
            trusted = true;
            break;
        }
        match chain.get(i + 1) {
            Some(issuer) => verify_link(cert, &spki_key(issuer)?)?,
            // The top of the chain: it must be signed by one of the roots.
            None => trusted = signed_by_anchor(cert, anchors),
        }
    }
    if !trusted {
        return Err(Refused::Chain("does not end at a trusted root"));
    }

    let valid_until = leaf
        .tbs_certificate()
        .validity()
        .not_after
        .to_unix_duration()
        .as_secs();
    Ok(SigningKey {
        key: spki_key(leaf)?,
        valid_until: i64::try_from(valid_until).unwrap_or(i64::MAX),
    })
}

fn valid_at(cert: &Certificate, now_unix: i64) -> bool {
    let validity = cert.tbs_certificate().validity();
    let secs = |d: Duration| i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
    secs(validity.not_before.to_unix_duration()) <= now_unix
        && now_unix <= secs(validity.not_after.to_unix_duration())
}

fn names_echo_api(cert: &Certificate) -> bool {
    let Ok(Some((_, SubjectAltName(names)))) =
        cert.tbs_certificate().get_extension::<SubjectAltName>()
    else {
        return false;
    };
    names.iter().any(
        |n| matches!(n, GeneralName::DnsName(d) if d.as_str().eq_ignore_ascii_case(ECHO_API_HOST)),
    )
}

fn is_ca(cert: &Certificate) -> bool {
    matches!(
        cert.tbs_certificate().get_extension::<BasicConstraints>(),
        Ok(Some((_, BasicConstraints { ca: true, .. })))
    )
}

fn spki_key(cert: &Certificate) -> Result<PublicKey, Refused> {
    let der = cert
        .tbs_certificate()
        .subject_public_key_info()
        .to_der()
        .map_err(|_| Refused::Chain("unreadable key"))?;
    PublicKey::from_public_key_der(&der).map_err(|_| Refused::Chain("not an RSA key"))
}

/// `cert` was signed by `issuer_key`.
fn verify_link(cert: &Certificate, issuer_key: &PublicKey) -> Result<(), Refused> {
    let tbs = cert
        .tbs_certificate()
        .to_der()
        .map_err(|_| Refused::Chain("unreadable certificate"))?;
    let raw = cert
        .signature()
        .as_bytes()
        .ok_or(Refused::Chain("odd signature"))?;
    let signature = Signature::try_from(raw).map_err(|_| Refused::Chain("malformed signature"))?;
    let key = issuer_key.clone();
    let ok = match cert.signature_algorithm().oid.to_string().as_str() {
        SHA256_RSA => VerifyingKey::<Sha256>::new(key)
            .verify(&tbs, &signature)
            .is_ok(),
        SHA384_RSA => VerifyingKey::<Sha384>::new(key)
            .verify(&tbs, &signature)
            .is_ok(),
        SHA512_RSA => VerifyingKey::<Sha512>::new(key)
            .verify(&tbs, &signature)
            .is_ok(),
        _ => return Err(Refused::Chain("unsupported signature algorithm")),
    };
    ok.then_some(()).ok_or(Refused::Chain(
        "a link is not signed by the next certificate",
    ))
}

/// The bytes inside a DER SEQUENCE, past its tag and length.
fn der_content(der: &[u8]) -> Option<&[u8]> {
    let (&len0, rest) = der.get(1..)?.split_first()?;
    let skip = if len0 & 0x80 == 0 {
        0
    } else {
        usize::from(len0 & 0x7f)
    };
    rest.get(skip..)
}

/// `cert` is itself one of the roots.
fn anchored_by_key(cert: &Certificate, anchors: &[Anchor]) -> bool {
    let Ok(der) = cert.tbs_certificate().subject_public_key_info().to_der() else {
        return false;
    };
    der_content(&der).is_some_and(|c| anchors.iter().any(|a| a.spki == c))
}

/// `cert` was issued by one of the roots, which it names, and is signed by its key.
fn signed_by_anchor(cert: &Certificate, anchors: &[Anchor]) -> bool {
    let Ok(issuer) = cert.tbs_certificate().issuer().to_der() else {
        return false;
    };
    let Some(issuer) = der_content(&issuer) else {
        return false;
    };
    anchors.iter().filter(|a| a.subject == issuer).any(|a| {
        // Put the header back on the key info to read it.
        let mut der = vec![0x30];
        push_len(&mut der, a.spki.len());
        der.extend_from_slice(a.spki);
        PublicKey::from_public_key_der(&der).is_ok_and(|key| verify_link(cert, &key).is_ok())
    })
}

fn push_len(out: &mut Vec<u8>, len: usize) {
    if len < 0x80 {
        out.push(u8::try_from(len).unwrap_or(0));
    } else {
        let bytes = len.to_be_bytes();
        let first = bytes
            .iter()
            .position(|b| *b != 0)
            .unwrap_or(bytes.len() - 1);
        out.push(0x80 | u8::try_from(bytes.len() - first).unwrap_or(0));
        out.extend_from_slice(&bytes[first..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_amazons_bucket_is_accepted() {
        let ok = cert_chain_url_ok;
        assert!(ok("https://s3.amazonaws.com/echo.api/echo-api-cert.pem"));
        assert!(ok(
            "https://s3.amazonaws.com:443/echo.api/echo-api-cert.pem"
        ));
        assert!(ok("HTTPS://S3.AMAZONAWS.COM/echo.api/echo-api-cert.pem"));
        // The examples Amazon's documentation lists as invalid, and a few more.
        assert!(!ok("http://s3.amazonaws.com/echo.api/echo-api-cert.pem"));
        assert!(!ok("https://notamazon.com/echo.api/echo-api-cert.pem"));
        assert!(!ok("https://s3.amazonaws.com/EcHo.aPi/echo-api-cert.pem"));
        assert!(!ok(
            "https://s3.amazonaws.com/invalid.path/echo-api-cert.pem"
        ));
        assert!(!ok(
            "https://s3.amazonaws.com:563/echo.api/echo-api-cert.pem"
        ));
        assert!(!ok("https://s3.amazonaws.com/echo.api/../evil/cert.pem"));
        assert!(!ok("https://s3.amazonaws.com.evil.com/echo.api/cert.pem"));
        assert!(!ok("https://user@s3.amazonaws.com/echo.api/cert.pem"));
        assert!(!ok("https://evil.com/s3.amazonaws.com/echo.api/cert.pem"));
        assert!(!ok("not a url"));
        assert!(!ok(""));
    }

    #[test]
    fn timestamps_must_be_recent_in_both_directions() {
        let now = 1_700_000_000;
        let at = |secs: i64| {
            chrono::DateTime::from_timestamp(secs, 0)
                .unwrap()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        };
        assert!(timestamp_fresh(&at(now), now));
        assert!(timestamp_fresh(&at(now - 150), now));
        assert!(timestamp_fresh(&at(now + 150), now));
        assert!(!timestamp_fresh(&at(now - 151), now));
        assert!(!timestamp_fresh(&at(now + 151), now));
        assert!(!timestamp_fresh("yesterday", now));
        assert!(!timestamp_fresh("", now));
    }

    #[test]
    fn der_header_is_skipped() {
        assert_eq!(der_content(&[0x30, 0x03, 1, 2, 3]), Some(&[1, 2, 3][..]));
        let mut long = vec![0x30, 0x82, 0x01, 0x00];
        long.extend(std::iter::repeat_n(7u8, 256));
        assert_eq!(der_content(&long).map(<[u8]>::len), Some(256));
        assert_eq!(der_content(&[]), None);
        let mut out = Vec::new();
        push_len(&mut out, 290);
        assert_eq!(out, [0x82, 0x01, 0x22]);
    }

    /// Amazon's real certificate chain, public data from
    /// `s3.amazonaws.com/echo.api/echo-api-cert-10.pem`, valid in early 2022.
    const AMAZON_CHAIN: &[u8] = include_bytes!("../tests/fixtures/echo-api-cert-10.pem");
    const MARCH_2022: i64 = 1_646_000_000;

    #[test]
    fn amazons_real_chain_checks_out_while_valid() {
        let key = verify_chain(AMAZON_CHAIN, MARCH_2022, &mozilla_roots());
        assert!(key.is_ok(), "{:?}", key.err());
    }

    #[test]
    fn amazons_real_chain_is_refused_once_expired_or_before_it_began() {
        let roots = mozilla_roots();
        // The signing certificate ended in August 2022, and began in August 2021.
        assert!(matches!(
            verify_chain(AMAZON_CHAIN, 1_680_000_000, &roots),
            Err(Refused::Chain(_))
        ));
        assert!(matches!(
            verify_chain(AMAZON_CHAIN, 1_600_000_000, &roots),
            Err(Refused::Chain(_))
        ));
    }

    #[test]
    fn amazons_real_chain_is_refused_with_no_trusted_roots() {
        let nobody: Vec<Anchor> = Vec::new();
        assert_eq!(
            verify_chain(AMAZON_CHAIN, MARCH_2022, &nobody).err(),
            Some(Refused::Chain("does not end at a trusted root"))
        );
    }

    #[test]
    fn garbage_is_not_a_chain() {
        let roots = mozilla_roots();
        assert!(verify_chain(b"", MARCH_2022, &roots).is_err());
        assert!(verify_chain(
            b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
            MARCH_2022,
            &roots
        )
        .is_err());
        // Just the first certificate: a chain needs the issuers.
        let pem = std::str::from_utf8(AMAZON_CHAIN).unwrap();
        let first = &pem[..pem.find("-----END CERTIFICATE-----").unwrap() + 25];
        assert!(verify_chain(first.as_bytes(), MARCH_2022, &roots).is_err());
    }

    // ---- a chain made here, to test what Amazon's real one can't: the body signature ----

    use std::str::FromStr;

    use getrandom::SysRng;
    use rsa::signature::{SignatureEncoding, Signer};
    use rsa::PrivateKey;
    use x509_cert::builder::profile::BuilderProfile;
    use x509_cert::builder::{Builder, CertificateBuilder, Result as BuildResult};
    use x509_cert::der::asn1::Ia5String;
    use x509_cert::der::pem::LineEnding;
    use x509_cert::der::EncodePem;
    use x509_cert::ext::{Extension, ToExtension};
    use x509_cert::name::Name;
    use x509_cert::serial_number::SerialNumber;
    use x509_cert::spki::SubjectPublicKeyInfoOwned;
    use x509_cert::time::Validity;

    struct Profile {
        subject: Name,
        issuer: Name,
        ca: bool,
        san: Option<&'static str>,
    }

    impl BuilderProfile for Profile {
        fn get_issuer(&self, _: &Name) -> Name {
            self.issuer.clone()
        }
        fn get_subject(&self) -> Name {
            self.subject.clone()
        }
        fn build_extensions(
            &self,
            _: rsa::pkcs8::spki::SubjectPublicKeyInfoRef<'_>,
            _: rsa::pkcs8::spki::SubjectPublicKeyInfoRef<'_>,
            _: &x509_cert::certificate::TbsCertificate,
        ) -> BuildResult<Vec<Extension>> {
            let mut out = vec![BasicConstraints {
                ca: self.ca,
                path_len_constraint: None,
            }
            .to_extension(&self.subject, &[])?];
            if let Some(dns) = self.san {
                let san = SubjectAltName(vec![GeneralName::DnsName(Ia5String::new(dns)?)]);
                out.push(san.to_extension(&self.subject, &out)?);
            }
            Ok(out)
        }
    }

    type Signer256 = rsa::pkcs1v15::SigningKey<Sha256>;

    fn new_key() -> Signer256 {
        Signer256::new(PrivateKey::new(&mut SysRng, 2048).unwrap())
    }

    fn certificate(
        subject: &str,
        key: &Signer256,
        issuer: (&str, &Signer256),
        ca: bool,
        san: Option<&'static str>,
        valid_for: Duration,
    ) -> Certificate {
        use rsa::signature::Keypair;
        let profile = Profile {
            subject: Name::from_str(subject).unwrap(),
            issuer: Name::from_str(issuer.0).unwrap(),
            ca,
            san,
        };
        let spki = SubjectPublicKeyInfoOwned::from_key(&key.verifying_key()).unwrap();
        let validity = Validity::from_now(valid_for).unwrap();
        CertificateBuilder::new(profile, SerialNumber::from(1u32), validity, spki)
            .unwrap()
            .build::<_, rsa::pkcs1v15::Signature>(issuer.1)
            .unwrap()
    }

    /// A made-up root, a certificate it issued, and the key of that certificate.
    struct Pki {
        chain_pem: Vec<u8>,
        leaf_key: Signer256,
        root_subject: Vec<u8>,
        root_spki: Vec<u8>,
        now: i64,
    }

    impl Pki {
        fn anchors(&self) -> Vec<Anchor<'_>> {
            vec![Anchor {
                subject: &self.root_subject,
                spki: &self.root_spki,
            }]
        }
    }

    fn pki(leaf_san: Option<&'static str>, leaf_is_ca: bool) -> Pki {
        let root_key = new_key();
        let leaf_key = new_key();
        let hour = Duration::from_secs(3600);
        let root = certificate(
            "CN=Test Root",
            &root_key,
            ("CN=Test Root", &root_key),
            true,
            None,
            hour,
        );
        let leaf = certificate(
            "CN=echo-api.amazon.com",
            &leaf_key,
            ("CN=Test Root", &root_key),
            leaf_is_ca,
            leaf_san,
            hour,
        );
        let mut chain_pem = leaf.to_pem(LineEnding::LF).unwrap().into_bytes();
        chain_pem.extend(root.to_pem(LineEnding::LF).unwrap().into_bytes());
        let tbs = root.tbs_certificate();
        let content = |der: Vec<u8>| der_content(&der).unwrap().to_vec();
        Pki {
            chain_pem,
            leaf_key,
            root_subject: content(tbs.subject().to_der().unwrap()),
            root_spki: content(tbs.subject_public_key_info().to_der().unwrap()),
            now: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                .try_into()
                .unwrap(),
        }
    }

    fn sign(key: &Signer256, body: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(key.sign(body).to_bytes())
    }

    #[test]
    fn a_body_signed_by_the_chains_key_is_accepted_and_any_change_is_not() {
        let pki = pki(Some("echo-api.amazon.com"), false);
        let key = verify_chain(&pki.chain_pem, pki.now, &pki.anchors()).unwrap();
        let body = br#"{"request":{"type":"IntentRequest"}}"#;
        let signature = sign(&pki.leaf_key, body);
        assert_eq!(verify_body(&key, &signature, body), Ok(()));
        assert!(verify_body(&key, &signature, br#"{"request":{"type":"IntentRequesT"}}"#).is_err());
        assert!(verify_body(&key, &signature, b"").is_err());
        assert!(verify_body(&key, "not base64!", body).is_err());
        assert!(verify_body(&key, "", body).is_err());
        // Someone else's signature, however well formed.
        let stranger = sign(&new_key(), body);
        assert!(verify_body(&key, &stranger, body).is_err());
        // The key is good until its certificate ends, about an hour from now.
        assert!(key.valid_until > pki.now && key.valid_until <= pki.now + 3700);
    }

    #[test]
    fn the_chain_is_refused_when_it_is_not_for_echo_api_or_not_trusted() {
        let anchors_of = |p: &Pki| (p.root_subject.clone(), p.root_spki.clone());

        let wrong_name = pki(Some("example.com"), false);
        assert_eq!(
            verify_chain(&wrong_name.chain_pem, wrong_name.now, &wrong_name.anchors()).err(),
            Some(Refused::Chain("not for echo-api.amazon.com"))
        );
        let no_name = pki(None, false);
        assert!(verify_chain(&no_name.chain_pem, no_name.now, &no_name.anchors()).is_err());
        let a_ca = pki(Some("echo-api.amazon.com"), true);
        assert_eq!(
            verify_chain(&a_ca.chain_pem, a_ca.now, &a_ca.anchors()).err(),
            Some(Refused::Chain("the signing certificate is a CA"))
        );

        // A chain that is fine, but whose root is not one we trust.
        let good = pki(Some("echo-api.amazon.com"), false);
        let other = pki(Some("echo-api.amazon.com"), false);
        let (subject, spki) = anchors_of(&other);
        let strangers = [Anchor {
            subject: &subject,
            spki: &spki,
        }];
        assert!(verify_chain(&good.chain_pem, good.now, &strangers).is_err());
        assert!(verify_chain(&good.chain_pem, good.now, &mozilla_roots()).is_err());
        // And past the hour it was issued for, even with the right root.
        assert!(verify_chain(&good.chain_pem, good.now + 7200, &good.anchors()).is_err());
    }
}
