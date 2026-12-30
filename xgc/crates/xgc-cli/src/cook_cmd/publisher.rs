//! 发布密钥只由签发命令读取。核验端的信任依据必须由调用者显式给出。

use std::path::Path;
use std::process::ExitCode;

use xgc_asset::publisher::{generate_key, sign_package, PublisherProof};
use xgc_asset::verify_manifest_with_file;

use super::{command_result, CommandResult};

pub(crate) fn run(command: &str, args: impl Iterator<Item = String>) -> ExitCode {
    let args: Vec<_> = args.collect();
    command_result(execute(command, &args))
}

fn execute(command: &str, args: &[String]) -> CommandResult {
    let publisher = match (command, args) {
        ("publisher-keygen", [key]) => generate_key(Path::new(key)),
        ("sign-package", [root, key, signature]) => {
            sign_package(Path::new(root), Path::new(key), Path::new(signature))
        }
        ("verify-package", [pak, flag, public])
            if flag == "--publisher" && Path::new(pak).extension().is_some_and(|s| s == "xgpak") => {
            let archive = xgc_asset::game::Archive::open(Path::new(pak), None).map_err(|e| (1,e))?;
            if !archive.publisher().is_some_and(|key| key.eq_ignore_ascii_case(public)) {
                return Err((1, "资源包未签发或与指定发布者不符".into()));
            }
            let verified = archive.verify(None, |_| None).map_err(|e| (1, e.join("\n")))?;
            println!("verify-package: 发布者签名验证通过，{} 个文件", verified.manifest.files.len());
            return Ok(());
        }
        ("verify-package", [root, flag, public, signature]) if flag == "--publisher" => {
            let proof = read(public, signature)?;
            let verified = verify_manifest_with_file(Path::new(root), Some(&proof), |_| None)
                .map_err(|errors| (1, errors.join("\n")))?
                .ok_or_else(|| (1, "缺少包清单 cook.json".into()))?;
            println!(
                "verify-package: 发布者签名验证通过，{} 个文件",
                verified.manifest.files.len()
            );
            return Ok(());
        }
        _ => {
            let usage = match command {
                "publisher-keygen" => "publisher-keygen <新私钥文件>",
                "sign-package" => "sign-package <包目录> <私钥文件> <新签名文件>",
                _ => "verify-package <包目录> --publisher <公钥hex> <签名文件> | verify-package <游戏.xgpak> --publisher <公钥hex>",
            };
            return Err((2, format!("用法：xgc {usage}")));
        }
    }
    .map_err(|err| (1, err))?;
    println!("publisher={publisher}");
    Ok(())
}

pub(super) fn read(public: &str, signature: &str) -> Result<PublisherProof, (u8, String)> {
    if public.starts_with("--") || signature.starts_with("--") {
        return Err((2, "--publisher 需要公钥和签名文件".into()));
    }
    PublisherProof::read(public, Path::new(signature)).map_err(|err| (1, err))
}
