use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
pub(crate) fn check(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("Некорректный пакет или изменённые данные"))
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub path: String,
    pub sha256: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub target_package: String,
    pub files: Vec<Payload>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub client_versions: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
}
pub fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
impl Manifest {
    pub fn parse(b: &[u8]) -> io::Result<Self> {
        let m: Self = serde_json::from_slice(b)?;
        check(
            m.files.len() == 1
                && !m.name.trim().is_empty()
                && !m.version.trim().is_empty()
                && m.client_versions.iter().all(|v| !v.trim().is_empty()),
        )?;
        for s in [&m.id, &m.target_package] {
            check(
                (1..=100).contains(&s.len())
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            )?;
        }
        let f = &m.files[0];
        check(
            f.path.to_lowercase().ends_with(".gpk")
                && f.sha256.len() == 64
                && f.sha256.bytes().all(|x| x.is_ascii_hexdigit()),
        )?;
        Ok(m)
    }
    pub fn verify(&self, b: &[u8]) -> io::Result<()> {
        check(
            b.starts_with(&[0xc1, 0x83, 0x2a, 0x9e])
                && digest(b).eq_ignore_ascii_case(&self.files[0].sha256),
        )
    }
}
#[test]
fn validation() {
    assert!(Manifest::parse(b"{}").is_err());
    let mut v = serde_json::json!({"id":"abc","name":"X","version":"1","target_package":"a","files":[{"path":"x.gpk","sha256":"0".repeat(64)}]});
    assert!(
        Manifest::parse(v.to_string().as_bytes())
            .unwrap()
            .verify(b"bad")
            .is_err()
    );
    v["id"] = "../".into();
    assert!(Manifest::parse(v.to_string().as_bytes()).is_err());
}
