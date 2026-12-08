#[cfg(windows)]
pub fn digest(bytes: &[u8]) -> [u8; 32] {
    use std::ptr;
    use windows_sys::Win32::Security::Cryptography::{
        BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider,
        BCRYPT_SHA256_ALGORITHM,
    };

    let len = u32::try_from(bytes.len()).expect("描述文件长度超出 CNG 单次输入上限");
    let mut algorithm = Default::default();
    let mut digest = [0; 32];
    // CNG 只在调用期读取这些字节；输出与句柄都由调用方持有。
    let (hash, close) = unsafe {
        let open =
            BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_SHA256_ALGORITHM, ptr::null(), 0);
        assert_eq!(open, 0, "CNG 无法打开 SHA-256 提供程序");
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
    assert_eq!(hash, 0, "CNG SHA-256 失败");
    assert_eq!(close, 0, "CNG SHA-256 提供程序关闭失败");
    digest
}

#[cfg(not(windows))]
pub fn digest(_bytes: &[u8]) -> [u8; 32] {
    panic!("BehaviorsDemo DLL 示例需在 Windows 上构建和回放");
}
