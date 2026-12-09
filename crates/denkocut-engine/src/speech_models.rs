// SPDX-License-Identifier: AGPL-3.0-only
//! Each file's size and SHA-256 are fixed here, and a file is only put in
//! place once both match. A stopped download leaves a `.part` file that the
//! next one resumes.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::error::{conflict, failed, Result};
use crate::tools::search_roots;
use crate::transcribe::SpeechEngine;

pub struct ModelFile {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

pub struct SpeechModel {
    repo: &'static str,
    /// `None` for a single file kept in the models folder itself.
    pub folder: Option<&'static str>,
    pub files: &'static [ModelFile],
}

pub const WHISPER_TURBO: SpeechModel = SpeechModel {
    repo: "ggerganov/whisper.cpp",
    folder: None,
    files: &[ModelFile {
        name: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    }],
};

/// Silero VAD (MIT). Small, so it comes with every engine's download.
pub const SPEECH_CHECK: SpeechModel = SpeechModel {
    repo: "ggml-org/whisper-vad",
    folder: None,
    files: &[ModelFile {
        name: "ggml-silero-v5.1.2.bin",
        bytes: 885_098,
        sha256: "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf",
    }],
};

pub const PARAKEET_V2: SpeechModel = SpeechModel {
    repo: "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8",
    folder: Some("parakeet-tdt-0.6b-v2-int8"),
    files: &[
        ModelFile {
            name: "encoder.int8.onnx",
            bytes: 652_282_309,
            sha256: "92a10bd9c23936ea0566c29f963bc57c2a5df4261b6a8921c39abea66557ca8b",
        },
        ModelFile {
            name: "decoder.int8.onnx",
            bytes: 7_257_753,
            sha256: "4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41",
        },
        ModelFile {
            name: "joiner.int8.onnx",
            bytes: 1_739_080,
            sha256: "77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428",
        },
        ModelFile {
            name: "tokens.txt",
            bytes: 9_384,
            sha256: "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d",
        },
    ],
};

pub const PARAKEET_V3: SpeechModel = SpeechModel {
    repo: "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8",
    folder: Some("parakeet-tdt-0.6b-v3-int8"),
    files: &[
        ModelFile {
            name: "encoder.int8.onnx",
            bytes: 652_282_294,
            sha256: "1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479",
        },
        ModelFile {
            name: "decoder.int8.onnx",
            bytes: 11_845_274,
            sha256: "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5",
        },
        ModelFile {
            name: "joiner.int8.onnx",
            bytes: 6_355_277,
            sha256: "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
        },
        ModelFile {
            name: "tokens.txt",
            bytes: 93_939,
            sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
        },
    ],
};

/// CLIP ViT-B/32 (MIT), 8-bit, for `find`.
pub const FIND_MODEL: SpeechModel = SpeechModel {
    repo: "Xenova/clip-vit-base-patch32",
    folder: Some("clip-vit-b32"),
    files: &[
        ModelFile {
            name: "onnx/vision_model_quantized.onnx",
            bytes: 89_117_001,
            sha256: "583fd1110a514667812fee7d684952aaf82a99b959760c8d7dca7e0ab9839299",
        },
        ModelFile {
            name: "onnx/text_model_quantized.onnx",
            bytes: 64_504_507,
            sha256: "73baab855d406190da9faa498cfedf65f15cf309f4cc7385b7b032e6d08e5c3a",
        },
        ModelFile {
            name: "vocab.json",
            bytes: 862_328,
            sha256: "5047b556ce86ccaf6aa22b3ffccfc52d391ea4accdab9c2f2407da5b742d4363",
        },
        ModelFile {
            name: "merges.txt",
            bytes: 524_619,
            sha256: "9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a",
        },
    ],
};

impl ModelFile {
    pub fn local_name(&self) -> &'static str {
        self.name.rsplit('/').next().unwrap_or(self.name)
    }
}

impl SpeechModel {
    /// `None` for a cloud service.
    pub fn for_engine(engine: SpeechEngine) -> Option<&'static SpeechModel> {
        match engine {
            SpeechEngine::Whisper => Some(&WHISPER_TURBO),
            SpeechEngine::ParakeetV2 => Some(&PARAKEET_V2),
            SpeechEngine::ParakeetV3 => Some(&PARAKEET_V3),
            _ => None,
        }
    }

    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    pub fn path_in(&self, models: &Path) -> PathBuf {
        match self.folder {
            Some(folder) => models.join(folder),
            None => models.join(self.files[0].name),
        }
    }
}

/// A `models/` folder that's already there is the dev layout.
pub fn downloads_dir() -> Result<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if let Some(dir) = var("DENKOCUT_MODELS_DIR") {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dev) = search_roots()
        .into_iter()
        .map(|r| r.join("models"))
        .find(|d| d.is_dir())
    {
        return Ok(dev);
    }
    Ok(local_data_dir()?.join("models"))
}

/// For large data (downloaded models, reference videos), so it doesn't roam.
pub fn local_data_dir() -> Result<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let data = if cfg!(windows) {
        var("LOCALAPPDATA").map(|d| PathBuf::from(d).join("DenkoCut"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/DenkoCut"))
    } else {
        var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|d| d.join("denkocut"))
    };
    data.ok_or_else(|| {
        conflict("couldn't find this computer's local data folder (no LOCALAPPDATA or HOME). Set DENKOCUT_MODELS_DIR or DENKOCUT_REFERENCES_DIR.")
    })
}

/// Set by `stop`; a download checks it between reads.
static STOP: AtomicBool = AtomicBool::new(false);

/// What's been downloaded stays, and the next download carries on from there.
pub fn stop() {
    STOP.store(true, Ordering::SeqCst);
}

pub(crate) fn start() {
    STOP.store(false, Ordering::SeqCst);
}

pub(crate) fn http() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .into()
}

pub(crate) struct Want<'a> {
    pub name: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
}

pub fn download(model: &SpeechModel, label: &str, models: &Path, say: &dyn Fn(&str)) -> Result<()> {
    start();
    let dir = model
        .folder
        .map_or_else(|| models.to_path_buf(), |f| models.join(f));
    fs::create_dir_all(&dir)?;
    let agent = http();
    let total = model.bytes();
    let mut before: u64 = 0;
    for file in model.files {
        let dest = dir.join(file.local_name());
        if fs::metadata(&dest).is_ok_and(|m| m.len() == file.bytes) {
            before += file.bytes;
            continue;
        }
        let url = format!(
            "https://huggingface.co/{}/resolve/main/{}",
            model.repo, file.name
        );
        let progress = |done: u64| {
            say(&format!(
                "Downloading {label}: {} of {} MB",
                (before + done) / 1_000_000,
                total.div_ceil(1_000_000)
            ))
        };
        let want = Want {
            name: file.local_name(),
            bytes: file.bytes,
            sha256: file.sha256,
        };
        download_file(&agent, &url, "Hugging Face", &want, &dest, &progress)?;
        before += file.bytes;
    }
    say(&format!("Downloaded {label}"));
    Ok(())
}

/// `from` names the source in errors.
pub(crate) fn download_file(
    agent: &ureq::Agent,
    url: &str,
    from: &str,
    file: &Want,
    dest: &Path,
    progress: &dyn Fn(u64),
) -> Result<()> {
    let part = dest.with_file_name(format!("{}.part", file.name));
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > file.bytes {
        fs::remove_file(&part)?;
        have = 0;
    }
    let mut hash = Sha256::new();
    if have > 0 {
        let mut kept = fs::File::open(&part)?;
        std::io::copy(&mut kept, &mut hash)?;
    }
    if have < file.bytes {
        let mut request = agent.get(url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let response = request.call().map_err(|e| {
            failed(format!(
                "couldn't reach {from} to download {}: {e}",
                file.name
            ))
        })?;
        let status = response.status().as_u16();
        if have > 0 && status == 200 {
            // The server sent the whole file instead of the rest.
            hash = Sha256::new();
            have = 0;
        } else if !(200..300).contains(&status) {
            return Err(failed(format!(
                "{from} answered {status} for {}. Try again later.",
                file.name
            )));
        }
        let mut out = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(have > 0)
            .truncate(have == 0)
            .open(&part)?;
        let mut body = response.into_body().into_reader();
        let mut buf = vec![0u8; 1 << 16];
        let mut said = have;
        progress(have);
        while have < file.bytes {
            if STOP.load(Ordering::SeqCst) {
                return Err(failed(
                    "the download was stopped. Download again to carry on.",
                ));
            }
            let n = body.read(&mut buf).map_err(|e| {
                failed(format!(
                    "the download of {} broke off: {e}. Download again to carry on.",
                    file.name
                ))
            })?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            have += n as u64;
            if have - said >= 4_000_000 {
                progress(have);
                said = have;
            }
        }
        out.flush()?;
    }
    let sha: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if have != file.bytes || sha != file.sha256 {
        let _ = fs::remove_file(&part);
        return Err(failed(format!(
            "{} didn't match what its publisher released, so it wasn't used. Download again.",
            file.name
        )));
    }
    fs::rename(&part, dest)?;
    Ok(())
}

pub fn remove(model: &SpeechModel, models: &Path) -> Result<()> {
    match model.folder {
        Some(folder) => {
            let dir = models.join(folder);
            if dir.is_dir() {
                for file in model.files {
                    let name = file.local_name();
                    for name in [name.to_string(), format!("{name}.part")] {
                        let path = dir.join(name);
                        if path.is_file() {
                            fs::remove_file(path)?;
                        }
                    }
                }
                // Only when nothing else was put in it.
                let _ = fs::remove_dir(&dir);
            }
        }
        None => {
            let file = models.join(model.files[0].name);
            for path in [
                file.clone(),
                file.with_file_name(format!("{}.part", model.files[0].name)),
            ] {
                if path.is_file() {
                    fs::remove_file(path)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_local_engine_has_a_model_and_services_have_none() {
        assert_eq!(
            SpeechModel::for_engine(SpeechEngine::Whisper)
                .unwrap()
                .bytes(),
            574_041_195
        );
        assert!(
            SpeechModel::for_engine(SpeechEngine::ParakeetV2)
                .unwrap()
                .bytes()
                > 600_000_000
        );
        assert!(
            SpeechModel::for_engine(SpeechEngine::ParakeetV3)
                .unwrap()
                .bytes()
                > 600_000_000
        );
        assert!(SpeechModel::for_engine(SpeechEngine::Deepgram).is_none());
    }

    #[test]
    fn a_model_lives_in_its_folder_or_as_one_file() {
        let models = Path::new("models");
        assert_eq!(
            WHISPER_TURBO.path_in(models),
            models.join("ggml-large-v3-turbo-q5_0.bin")
        );
        assert_eq!(
            PARAKEET_V3.path_in(models),
            models.join("parakeet-tdt-0.6b-v3-int8")
        );
    }

    #[test]
    fn the_find_model_downloads_to_the_names_find_reads() {
        let names: Vec<&str> = FIND_MODEL.files.iter().map(ModelFile::local_name).collect();
        assert_eq!(
            names,
            [
                crate::find::VISION,
                crate::find::TEXT,
                "vocab.json",
                "merges.txt"
            ]
        );
        assert_eq!(FIND_MODEL.bytes(), 155_008_455);
    }

    #[test]
    fn removing_deletes_only_the_models_files() {
        let models = std::env::temp_dir().join(format!("denkocut-models-{}", std::process::id()));
        let dir = models.join("parakeet-tdt-0.6b-v2-int8");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tokens.txt"), "x").unwrap();
        fs::write(dir.join("encoder.int8.onnx.part"), "x").unwrap();
        fs::write(models.join("mine.txt"), "x").unwrap();
        remove(&PARAKEET_V2, &models).unwrap();
        assert!(!dir.exists());
        assert!(models.join("mine.txt").is_file());
        let _ = fs::remove_dir_all(&models);
    }
}
