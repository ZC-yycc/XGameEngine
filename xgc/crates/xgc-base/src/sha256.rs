//! Windows 上的 SHA-256。原生库和描述必须对照原始字节，而不是重新序列化的 JSON。

use std::{io, ptr};
use windows_sys::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider, BCRYPT_SHA256_ALGORITHM,
};

#[allow(unsafe_code)]
pub fn sha256(bytes: &[u8]) -> io::Result<[u8; 32]> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "超出 SHA-256 单次输入上限"))?;
    let mut algorithm = ptr::null_mut();
    let mut digest = [0; 32];
    let status_error =
        |call, status| io::Error::other(format!("{call} 失败（NTSTATUS {status:#x}）"));
    // CNG 的输入指针仅在调用期读；算法句柄在成功打开后的所有分支关闭。
    let (hash, close) = unsafe {
        let open =
            BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_SHA256_ALGORITHM, ptr::null(), 0);
        if open < 0 {
            return Err(status_error("BCryptOpenAlgorithmProvider", open));
        }
        let hash = BCryptHash(
            algorithm,
            ptr::null_mut(),
            0,
            bytes.as_ptr().cast_mut(),
            len,
            digest.as_mut_ptr(),
            digest.len() as u32,
        );
        (hash, BCryptCloseAlgorithmProvider(algorithm, 0))
    };
    if hash < 0 {
        Err(status_error("BCryptHash", hash))
    } else if close < 0 {
        Err(status_error("BCryptCloseAlgorithmProvider", close))
    } else {
        Ok(digest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_sha256_matches_known_vector() {
        let digest = sha256(b"abc").unwrap();
        let hex = digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
