//! 包外的发布者凭据。签名只绑定已复核的清单承诺，不能授予原生插件执行权限。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use zeroize::Zeroizing;

use super::publish::{output_path, reject_nested_package, within};
use super::{verify_manifest, CookManifest};
use crate::is_link;

/// 调用者通过独立渠道信任公钥。签名文件不提供密钥，也不携带算法选择。
pub struct PublisherProof {
    public: [u8; 32],
    signature: [u8; 64],
}

impl PublisherProof {
    pub fn read(public_key: &str, signature: &Path) -> Result<Self, String> {
        Self::from_bytes(public_key, &read_bounded(signature, "签名", 64)?)
    }

    pub(super) fn from_bytes(public_key: &str, signature: &[u8]) -> Result<Self, String> {
        if public_key.len() != 64 || !public_key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("发布者公钥必须是 64 位十六进制字符串".into());
        }
        let mut public = [0; 32];
        for (index, byte) in public.iter_mut().enumerate() {
            let at = index * 2;
            *byte = u8::from_str_radix(&public_key[at..at + 2], 16).expect("已检查十六进制");
        }
        let signature = signature.try_into().map_err(|_| "发布者签名应为 64 字节")?;
        Ok(Self { public, signature })
    }

    pub(super) fn verify(&self, manifest: &CookManifest) -> Result<(), String> {
        UnparsedPublicKey::new(&ED25519, self.public)
            .verify(&message(manifest), &self.signature)
            .map_err(|_| "发布者签名与指定公钥或包清单不匹配".into())
    }
}

// 域前缀避免把签发给其他用途的普通摘要当成发布授权。清单摘要由解析入口重新计算，
// 涵盖完整文件表、运行配置、场景目录和版本。不能另开一次 cook.json 决定签名对象。
fn message(manifest: &CookManifest) -> Vec<u8> {
    [
        b"xgc-publisher-v1\0".as_slice(),
        manifest.signature.as_bytes(),
    ]
    .concat()
}

fn public_hex(key: &Ed25519KeyPair) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in key.public_key().as_ref() {
        write!(hex, "{byte:02x}").expect("写入字符串");
    }
    hex
}

/// 私钥只在发布端生成，持久化格式为含公钥的 PKCS#8 v2 DER。
pub fn generate_key(path: &Path) -> Result<String, String> {
    let path = external_output(path)?;
    let document =
        Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| "生成发布者密钥失败")?;
    let key = signing_key(document.as_ref())?;
    write_new(&path, "私钥", document.as_ref())?;
    Ok(public_hex(&key))
}

/// 只签完整验包通过的发布物。签名存放在包外，避免自引用和改写冻结目录。
pub fn sign_package(root: &Path, key: &Path, signature: &Path) -> Result<String, String> {
    let package = fs::canonicalize(root).map_err(|e| format!("解析包目录失败：{e}"))?;
    let signature = external_output(signature)?;
    let key_path = fs::canonicalize(key).map_err(|e| format!("解析私钥路径失败：{e}"))?;
    if within(&key_path, &package) {
        return Err("私钥与发布者签名必须保存在包目录之外".into());
    }
    let manifest = verify_manifest(root)
        .map_err(|issues| issues.join("\n"))?
        .ok_or("签名需要完整的 cook.json 清单")?;
    let (public, bytes) = sign_verified(&manifest, key)?;
    write_new(&signature, "签名", &bytes)?;
    Ok(public)
}

pub(super) fn sign_verified(
    manifest: &CookManifest,
    key: &Path,
) -> Result<(String, Vec<u8>), String> {
    let key = signing_key(&read_bounded(key, "私钥", 1024)?)?;
    Ok((
        public_hex(&key),
        key.sign(&message(manifest)).as_ref().to_vec(),
    ))
}

// 输出必须与任何已组好的包分开，尤其不能把新生成的私钥一起分发。
// 先解析输出的实际父目录，避免从项目目录的另一个入口写入包内。
fn external_output(path: &Path) -> Result<PathBuf, String> {
    let path = output_path(path)?;
    reject_nested_package(&path)?;
    Ok(path)
}

fn signing_key(bytes: &[u8]) -> Result<Ed25519KeyPair, String> {
    Ed25519KeyPair::from_pkcs8(bytes).map_err(|_| "需要有效的 Ed25519 PKCS#8 v2 私钥".into())
}

fn read_bounded(path: &Path, label: &str, limit: usize) -> Result<Zeroizing<Vec<u8>>, String> {
    let error = |e| format!("读取发布者{label}失败：{e}");
    let meta = fs::symlink_metadata(path).map_err(error)?;
    if is_link(&meta) || !meta.is_file() || meta.len() > limit as u64 {
        return Err(format!("发布者{label}必须是至多 {limit} 字节的普通文件"));
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(limit + 1));
    File::open(path)
        .map_err(error)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() as u64 != meta.len() {
        return Err(format!("读取期间发布者{label}长度变化"));
    }
    Ok(bytes)
}

fn write_new(path: &Path, label: &str, bytes: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // 禁止覆盖密钥或上一版回滚签名。写入不完整时返回失败，保留现场供发布者处理。
    options
        .open(path)
        .and_then(|mut file| file.write_all(bytes).and_then(|_| file.sync_all()))
        .map_err(|err| format!("新建发布者{label}失败：{err}"))
}
