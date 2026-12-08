//! Windows 上的 SHA-256。原生库和描述必须对照原始字节，而不是重新序列化的 JSON。

use std::io::{self, Read};
use std::ptr;

use windows_sys::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALGORITHM,
};

pub fn sha256(bytes: &[u8]) -> io::Result<[u8; 32]> {
    sha256_reader(bytes)
}

/// 一次只保留一块原始字节，计算打开的文件内容而不是仅检查清单里的摘要文字。
#[allow(unsafe_code)]
pub fn sha256_reader(reader: impl Read) -> io::Result<[u8; 32]> {
    let mut algorithm = ptr::null_mut();
    // SAFETY: 参数为静态算法名及有效出参，成功后由本函数关闭句柄。
    cng_status("BCryptOpenAlgorithmProvider", unsafe {
        BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_SHA256_ALGORITHM, ptr::null(), 0)
    })?;
    let mut hash = ptr::null_mut();
    // SAFETY: CNG 管理传入空指针的对象缓冲，无密钥。成功时 hash 是有效句柄。
    let result = cng_status("BCryptCreateHash", unsafe {
        BCryptCreateHash(
            algorithm,
            &mut hash,
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            0,
            0,
        )
    })
    .and_then(|()| {
        let digest = hash_chunks(hash, reader);
        // SAFETY: 上面已成功创建句柄，即使读取失败也必须释放。
        let destroy = cng_status("BCryptDestroyHash", unsafe { BCryptDestroyHash(hash) });
        digest.and_then(|digest| destroy.map(|()| digest))
    });
    // SAFETY: 算法句柄已成功打开，其哈希对象已先行释放。
    let close = cng_status("BCryptCloseAlgorithmProvider", unsafe {
        BCryptCloseAlgorithmProvider(algorithm, 0)
    });
    result.and_then(|digest| close.map(|()| digest))
}

#[allow(unsafe_code)]
fn hash_chunks(hash: BCRYPT_HASH_HANDLE, mut reader: impl Read) -> io::Result<[u8; 32]> {
    let mut chunk = [0; 64 * 1024];
    loop {
        let len = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(len) => len,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        let bytes = &mut chunk[..len];
        // SAFETY: 指针和长度来自本次读取的切片，CNG 仅在调用期间使用。
        cng_status("BCryptHashData", unsafe {
            BCryptHashData(hash, bytes.as_mut_ptr(), bytes.len() as u32, 0)
        })?;
    }
    let mut digest = [0; 32];
    // SAFETY: CNG 写入固定 32 字节的 SHA-256 出参。
    cng_status("BCryptFinishHash", unsafe {
        BCryptFinishHash(hash, digest.as_mut_ptr(), digest.len() as u32, 0)
    })?;
    Ok(digest)
}

fn cng_status(call: &str, status: i32) -> io::Result<()> {
    if status < 0 {
        Err(io::Error::other(format!(
            "{call} 失败（NTSTATUS {status:#x}）"
        )))
    } else {
        Ok(())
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

    #[test]
    fn windows_sha256_streams_known_multi_chunk_vector() {
        let reader = io::repeat(b'a').take(1_000_000);
        let hex = sha256_reader(reader)
            .unwrap()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(
            hex,
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }
}
