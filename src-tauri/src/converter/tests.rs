use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[allow(unused_imports)]
use super::{cli::*, drop_target::*, engines::*, overlay::*, state::*, types::*, watch::*};

    fn test_paths() -> ConverterPaths {
        let root = PathBuf::from(
            r"C:\Users\Test\AppData\Roaming\io.github.abdulllrahmandev.zenith\converter",
        );
        converter_paths_from_root(root)
    }

    #[test]
    fn parse_cli_stderr_line_handles_progress_file_and_noise() {
        assert_eq!(
            parse_cli_stderr_line(r#"{"event":"progress","source":"a.heic","fraction":0.45}"#),
            Some(CliEvent::Progress {
                source: "a.heic".to_string(),
                fraction: 0.45,
            })
        );

        assert_eq!(
            parse_cli_stderr_line(
                r#"{"event":"file","source":"a.heic","state":"Failed","errorKey":"MissingEngine:ffmpeg"}"#
            ),
            Some(CliEvent::FileDone {
                source: "a.heic".to_string(),
                outputs: Vec::new(),
                state: "Failed".to_string(),
                error: None,
                error_key: Some("MissingEngine:ffmpeg".to_string()),
                missing_engine: Some("ffmpeg".to_string()),
            })
        );

        assert_eq!(
            parse_cli_stderr_line(
                r#"{"event":"file","source":"b.mp4","state":"failed","outputs":[],"error":"No converter","errorKey":"error.no_route","needsEngines":["ffmpeg"]}"#
            ),
            Some(CliEvent::FileDone {
                source: "b.mp4".to_string(),
                outputs: Vec::new(),
                state: "failed".to_string(),
                error: Some("No converter".to_string()),
                error_key: Some("error.no_route".to_string()),
                missing_engine: Some("ffmpeg".to_string()),
            })
        );

        assert_eq!(parse_cli_stderr_line(""), None);
        assert_eq!(parse_cli_stderr_line("   \r\n  "), None);
        assert_eq!(parse_cli_stderr_line("not json at all"), None);
        assert_eq!(
            parse_cli_stderr_line(r#"{"event":"progress","source":"a.heic""#),
            None
        );
        assert_eq!(
            parse_cli_stderr_line(r#"{"event":"unknown","foo":1}"#),
            None
        );
    }

    #[test]
    fn map_cli_exit_code_surfaces_missing_engine_and_errors() {
        assert_eq!(
            map_cli_exit_code(Some(0), None, ""),
            Ok(CliOutcome::Completed)
        );
        assert_eq!(
            map_cli_exit_code(Some(1), Some("ffmpeg"), "some stderr"),
            Err("MISSING_ENGINE:ffmpeg".to_string())
        );

        let fail_err = map_cli_exit_code(Some(1), None, "codec unsupported").unwrap_err();
        assert!(fail_err.starts_with("CONVERSION_FAILED:"), "got: {fail_err}");
        assert!(fail_err.contains("codec unsupported"));

        let usage_err = map_cli_exit_code(Some(2), None, "filee: unknown format").unwrap_err();
        assert!(usage_err.starts_with("USAGE_ERROR:"), "got: {usage_err}");
        assert!(usage_err.contains("unknown format"));

        let nothing_err =
            map_cli_exit_code(Some(3), None, "filee: no files to convert.").unwrap_err();
        assert!(
            nothing_err.starts_with("NOTHING_TO_CONVERT:"),
            "got: {nothing_err}"
        );

        assert_eq!(
            map_cli_exit_code(None, None, ""),
            Err("CANCELLED".to_string())
        );
    }

    #[test]
    fn build_convert_args_includes_json_output_quality_and_crop() {
        let paths = test_paths();
        let req = ConvertRequest {
            job_id: "job-1".to_string(),
            inputs: vec![
                r"C:\Temp\cropped photo.png".to_string(),
                r"C:\Temp\second.heic".to_string(),
            ],
            to: "webp".to_string(),
            preset: None,
            output_dir: Some(r"C:\Out Dir".to_string()),
            quality: Some(85),
            pages: Some("1-3,5".to_string()),
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: Some(true),
            keep_dates: Some(true),
            zip: Some(true),
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };

        let args = build_convert_args(&req, &paths);
        assert_eq!(
            args,
            vec![
                "convert",
                r"C:\Temp\cropped photo.png",
                r"C:\Temp\second.heic",
                "--to",
                "webp",
                "-o",
                r"C:\Out Dir",
                "-q",
                "85",
                "--pages",
                "1-3,5",
                "--overwrite",
                "--keep-dates",
                "--zip",
                "--json",
            ]
        );

        let iso_req = ConvertRequest {
            job_id: "job-2".to_string(),
            inputs: vec![r"C:\Folder".to_string()],
            to: "iso".to_string(),
            preset: None,
            output_dir: None,
            quality: None,
            pages: None,
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: Some(false),
            keep_dates: None,
            zip: None,
            iso_filesystem: Some("udf201".to_string()),
            iso_label: Some("MY_DISC".to_string()),
            crop: None,
        };
        let iso_args = build_convert_args(&iso_req, &paths);
        assert_eq!(
            iso_args,
            vec![
                "convert",
                r"C:\Folder",
                "--to",
                "iso",
                "--iso-filesystem",
                "udf201",
                "--iso-label",
                "MY_DISC",
                "--json",
            ]
        );

        let preset_req = ConvertRequest {
            job_id: "job-3".to_string(),
            inputs: vec![r"C:\Doc.pdf".to_string()],
            to: "pdf".to_string(),
            preset: Some("compress-pdf".to_string()),
            output_dir: None,
            quality: None,
            pages: None,
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: None,
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&preset_req, &paths),
            vec![
                "convert",
                r"C:\Doc.pdf",
                "--preset",
                "compress-pdf",
                "--json",
            ]
        );

        let split_skip_req = ConvertRequest {
            job_id: "job-4".to_string(),
            inputs: vec![r"C:\Book.pdf".to_string()],
            to: "pdf".to_string(),
            preset: None,
            output_dir: None,
            quality: None,
            pages: Some("1-20".to_string()),
            split_every: Some(5),
            split_parts: Some(3),
            conflict: Some("skip".to_string()),
            overwrite: Some(true),
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&split_skip_req, &paths),
            vec![
                "convert",
                r"C:\Book.pdf",
                "--to",
                "pdf",
                "--pages",
                "1-20",
                "--split-every",
                "5",
                "--skip",
                "--json",
            ]
        );

        let parts_rename_req = ConvertRequest {
            job_id: "job-5".to_string(),
            inputs: vec![r"C:\Book.pdf".to_string()],
            to: "pdf".to_string(),
            preset: None,
            output_dir: None,
            quality: None,
            pages: None,
            split_every: None,
            split_parts: Some(4),
            conflict: Some("rename".to_string()),
            overwrite: Some(true),
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&parts_rename_req, &paths),
            vec![
                "convert",
                r"C:\Book.pdf",
                "--to",
                "pdf",
                "--split-parts",
                "4",
                "--json",
            ]
        );
    }

    #[test]
    fn converter_paths_and_isolated_env_stay_under_zenith_converter_root() {
        let paths = test_paths();
        assert_eq!(paths.bin_dir, paths.root.join("bin"));
        assert_eq!(paths.cli_exe, paths.root.join("bin").join("filee-cli.exe"));
        assert_eq!(paths.engines_dir, paths.root.join("engines"));
        assert_eq!(paths.state_file, paths.root.join("state.json"));
        assert_eq!(paths.downloads_dir, paths.root.join("downloads"));

        let args = vec!["convert".to_string(), "--json".to_string()];
        let cmd = build_cli_command(&paths.cli_exe, &args, &paths);
        assert_eq!(cmd.get_program(), paths.cli_exe.as_os_str());
        let envs: HashMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_string_lossy().to_string(), v?.to_string_lossy().to_string())))
            .collect();
        let expected_root = paths.root.to_string_lossy().to_string();
        for var in [
            "FILEE_DATA_DIR",
            "FILEE_APPDATA",
            "FILEE_HOME",
            "APPDATA",
            "LOCALAPPDATA",
        ] {
            assert_eq!(envs.get(var), Some(&expected_root));
        }
    }

    #[test]
    fn parse_cli_stdout_json_and_sha256_and_job_cancel_lifecycle() {
        let stdout = br#"{"preset":"webp","target":"webp","converted":1,"skipped":0,"failed":0,"files":[{"source":"a.png","state":"done","outputs":["a.webp"]}]}"#;
        let parsed = parse_cli_stdout_json(stdout).expect("valid stdout json");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].outputs, vec!["a.webp"]);
        assert_eq!(parse_cli_stdout_json(b"not json"), None);
        assert_eq!(parse_cli_stdout_json(b""), None);

        assert_eq!(
            compute_sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let job_id = format!("test-cancel-{}", std::process::id());
        let (guard, rx) = register_active_job(&job_id).expect("register job");
        assert!(attach_job_pid(&job_id, Some(424242)));
        assert_eq!(mark_job_cancelled(&job_id), Some(424242));
        assert!(*rx.borrow());
        assert!(!attach_job_pid(&job_id, Some(999)));
        drop(guard);
        assert!(active_jobs_map()
            .lock()
            .unwrap()
            .get(&job_id)
            .is_none());
    }

    #[test]
    fn parse_engines_list_json_extracts_status_and_sizes() {
        let raw = r#"{
            "platform": "win-x64",
            "engines": [
                {
                    "id": "libreoffice",
                    "status": "notinstalled",
                    "version": "26.2.6",
                    "downloadable": true,
                    "downloadSize": 422969790,
                    "installedSize": 1265000000,
                    "converters": ["libreoffice"]
                },
                {
                    "id": "ffmpeg",
                    "status": "installed",
                    "outdated": false,
                    "version": "9.1",
                    "downloadable": true,
                    "downloadSize": 104990867,
                    "installedSize": 272000000,
                    "converters": ["ffmpeg"]
                },
                {
                    "id": "pandoc",
                    "status": "owncopy",
                    "fromSystem": true,
                    "folder": "C:\\Program Files\\Pandoc",
                    "version": "3.13",
                    "downloadable": true,
                    "downloadSize": 42983200,
                    "installedSize": 236000000,
                    "converters": ["pandoc"]
                },
                {
                    "id": "upscayl-bin",
                    "status": "notinstalled",
                    "downloadable": false,
                    "unavailableReason": "No Filee download is available for win-arm64.",
                    "converters": ["upscaler"]
                }
            ]
        }"#;

        let parsed = parse_engines_list_json(raw).expect("valid engines json");
        assert_eq!(parsed.len(), 4);

        assert_eq!(
            parsed[0],
            EnginePackInfo {
                id: "libreoffice".to_string(),
                status: "notinstalled".to_string(),
                version: Some("26.2.6".to_string()),
                downloadable: true,
                download_size: 422_969_790,
                installed_size: 1_265_000_000,
                converters: vec!["libreoffice".to_string()],
                outdated: false,
                from_system: false,
                folder: None,
                unavailable_reason: None,
            }
        );
        assert_eq!(parsed[1].status, "installed");
        assert!(!parsed[1].outdated);
        assert_eq!(parsed[1].download_size, 104_990_867);

        assert_eq!(parsed[2].status, "owncopy");
        assert!(parsed[2].from_system);
        assert_eq!(
            parsed[2].folder.as_deref(),
            Some(r"C:\Program Files\Pandoc")
        );

        assert!(!parsed[3].downloadable);
        assert_eq!(
            parsed[3].unavailable_reason.as_deref(),
            Some("No Filee download is available for win-arm64.")
        );

        assert!(parse_engines_list_json("").is_err());
        assert!(parse_engines_list_json("not json").is_err());
        assert!(parse_engines_list_json("{}").is_err());
    }

    #[test]
    fn parse_engine_progress_line_handles_download_and_noise() {
        assert_eq!(
            parse_engine_progress_line(
                r#"{"id":"ffmpeg","stage":"downloading","component":"ffmpeg","fraction":0.45,"bytesDone":450,"bytesTotal":1000}"#
            ),
            Some(EngineInstallProgressEvent {
                id: "ffmpeg".to_string(),
                stage: "downloading".to_string(),
                component: "ffmpeg".to_string(),
                fraction: 0.45,
                bytes_done: 450,
                bytes_total: 1000,
            })
        );

        assert_eq!(
            parse_engine_progress_line(
                r#"  {"id":"libreoffice","stage":"unpacking","component":"h2orestart","fraction":1.2,"bytesDone":611297,"bytesTotal":611297}  "#
            ),
            Some(EngineInstallProgressEvent {
                id: "libreoffice".to_string(),
                stage: "unpacking".to_string(),
                component: "h2orestart".to_string(),
                fraction: 1.0,
                bytes_done: 611_297,
                bytes_total: 611_297,
            })
        );

        assert_eq!(parse_engine_progress_line(""), None);
        assert_eq!(parse_engine_progress_line("   \r\n  "), None);
        assert_eq!(parse_engine_progress_line("Downloading ffmpeg..."), None);
        assert_eq!(parse_engine_progress_line(r#"{"id":"ffmpeg""#), None);
        assert_eq!(
            parse_engine_progress_line(r#"{"id":"","stage":"downloading","fraction":0.5}"#),
            None
        );
    }

    #[test]
    fn fallback_engine_catalog_includes_all_ten_windows_packs() {
        let catalog = fallback_engine_catalog();
        let ids: Vec<&str> = catalog.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "libreoffice",
                "pandoc",
                "ghostscript",
                "ffmpeg",
                "calibre",
                "weasyprint",
                "tesseract",
                "upscayl-bin",
                "whisper",
                "exiftool",
            ]
        );
        for pack in catalog {
            assert_eq!(pack.status, "notinstalled");
            assert!(pack.downloadable);
            assert!(pack.download_size > 0);
            assert!(pack.installed_size > 0);
            assert!(!pack.converters.is_empty());
        }
    }

    #[test]
    fn validate_engine_id_accepts_slugs_and_rejects_injection() {
        assert_eq!(validate_engine_id("ffmpeg"), Ok("ffmpeg"));
        assert_eq!(validate_engine_id("upscayl-bin"), Ok("upscayl-bin"));
        assert_eq!(validate_engine_id("7zip"), Ok("7zip"));

        assert!(validate_engine_id("").is_err());
        assert!(validate_engine_id("-").is_err());
        assert!(validate_engine_id("-o").is_err());
        assert!(validate_engine_id("--help").is_err());
        assert!(validate_engine_id("ffmpeg-").is_err());
        assert!(validate_engine_id("foo--bar").is_err());
        assert!(validate_engine_id("FFmpeg").is_err());
        assert!(validate_engine_id("ffmpeg --help").is_err());
        assert!(validate_engine_id("../evil").is_err());
        assert!(validate_engine_id("ffmpeg&calc").is_err());
        assert!(validate_engine_id("ffmpeg_extra").is_err());
    }

    #[test]
    fn parse_sha256_sums_and_select_windows_portable_asset() {
        let sums = "\
# comment line\n\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  Filee-2.5.0-win-Setup.exe\n\
BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB *Filee-2.5.0-win-Portable.zip\n\
cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc  Filee-2.5.0-win-arm64-Portable.zip\n";

        assert_eq!(
            parse_sha256_sums_entry(sums, "Filee-2.5.0-win-Portable.zip").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(
            parse_sha256_sums_entry(sums, "missing.zip"),
            None
        );

        assert_eq!(
            parse_github_digest(Some(
                "sha256:ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789"
            ))
            .as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(parse_github_digest(Some("sha256:short")), None);

        let assets = vec![
            GitHubAsset {
                name: "Filee-2.5.0-linux-x64.tar.gz".to_string(),
                browser_download_url: "https://example.invalid/linux.tar.gz".to_string(),
                size: 100,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-win-arm64-Portable.zip".to_string(),
                browser_download_url: "https://example.invalid/arm64.zip".to_string(),
                size: 200,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-win-Portable.zip".to_string(),
                browser_download_url: "https://example.invalid/x64.zip".to_string(),
                size: 300,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-SHA256SUMS.txt".to_string(),
                browser_download_url: "https://example.invalid/sums.txt".to_string(),
                size: 400,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-SHA256SUMS.txt.sig".to_string(),
                browser_download_url: "https://example.invalid/sums.txt.sig".to_string(),
                size: 500,
                digest: None,
            },
        ];

        assert_eq!(
            select_windows_portable_asset(&assets, false).map(|a| a.name.as_str()),
            Some("Filee-2.5.0-win-Portable.zip")
        );
        assert_eq!(
            select_windows_portable_asset(&assets, true).map(|a| a.name.as_str()),
            Some("Filee-2.5.0-win-arm64-Portable.zip")
        );
        assert_eq!(
            find_windows_checksum_asset(&assets).map(|a| a.name.as_str()),
            Some("Filee-2.5.0-SHA256SUMS.txt")
        );
    }

    #[test]
    fn extract_portable_zip_verifies_sha256_and_skips_portable_marker() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let zip_path = base.join("portable.zip");
        let staging_dir = base.join("bin.staging");
        let bin_dir = base.join("bin");

        let zip_bytes = {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = zip::ZipWriter::new(&mut cursor);
                let opts = zip::write::SimpleFileOptions::default();
                writer.start_file("filee-cli.exe", opts).unwrap();
                writer.write_all(b"MZ-stub").unwrap();
                writer.start_file("filee.portable", opts).unwrap();
                writer.write_all(b"").unwrap();
                writer.start_file("engines/rhwp/rhwp.exe", opts).unwrap();
                writer.write_all(b"rhwp-stub").unwrap();
                writer.finish().unwrap();
            }
            cursor.into_inner()
        };
        std::fs::write(&zip_path, &zip_bytes).unwrap();
        let actual_sha = compute_sha256_hex(&zip_bytes);

        let wrong_sha = "0".repeat(64);
        let err = extract_portable_zip_verified(
            &zip_path,
            &staging_dir,
            &bin_dir,
            &wrong_sha,
            zip_bytes.len() as u64,
        )
        .unwrap_err();
        assert!(err.starts_with("INTEGRITY_ERROR:"), "got: {err}");

        let missing_sha_err = extract_portable_zip_verified(
            &zip_path,
            &staging_dir,
            &bin_dir,
            "",
            zip_bytes.len() as u64,
        )
        .unwrap_err();
        assert!(
            missing_sha_err.starts_with("INTEGRITY_ERROR:"),
            "got: {missing_sha_err}"
        );

        extract_portable_zip_verified(
            &zip_path,
            &staging_dir,
            &bin_dir,
            &actual_sha,
            zip_bytes.len() as u64,
        )
        .expect("verified extraction should succeed");

        assert!(bin_dir.join("filee-cli.exe").is_file());
        assert!(bin_dir.join("engines").join("rhwp").join("rhwp.exe").is_file());
        assert!(!bin_dir.join("filee.portable").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_expected_sha256_requires_verified_hash_and_detects_mismatch() {
        let sha_a = "a".repeat(64);
        let sha_b = "b".repeat(64);

        let missing = resolve_expected_sha256(None, None, "Filee-2.5.0-win-Portable.zip")
            .unwrap_err();
        assert!(missing.starts_with("INTEGRITY_ERROR:"), "got: {missing}");

        let disagree = resolve_expected_sha256(
            Some(sha_a.clone()),
            Some(sha_b),
            "Filee-2.5.0-win-Portable.zip",
        )
        .unwrap_err();
        assert!(disagree.starts_with("INTEGRITY_ERROR:"), "got: {disagree}");

        assert_eq!(
            resolve_expected_sha256(
                Some(sha_a.to_ascii_uppercase()),
                Some(sha_a.clone()),
                "Filee-2.5.0-win-Portable.zip",
            ),
            Ok(sha_a.clone())
        );
        assert_eq!(
            resolve_expected_sha256(None, Some(sha_a.clone()), "Filee-2.5.0-win-Portable.zip"),
            Ok(sha_a)
        );
    }

    #[test]
    fn should_open_converter_drag_arbitrates_all_guards() {
        assert!(!should_open_converter_drag(false, false, false, true, 100, 4));
        assert!(!should_open_converter_drag(true, true, false, true, 100, 4));
        assert!(!should_open_converter_drag(true, false, true, true, 100, 4));
        assert!(!should_open_converter_drag(true, false, false, false, 100, 4));
        assert!(!should_open_converter_drag(true, false, false, true, 15, 4));
        assert!(!should_open_converter_drag(true, false, false, true, -1, 4));

        assert!(should_open_converter_drag(true, false, false, true, 16, 4));
        assert!(should_open_converter_drag(true, false, false, true, 100, 4));
    }

    #[test]
    fn is_converter_drag_source_matches_file_managers_and_optional_browsers() {
        for class in ["CabinetWClass", "ExploreWClass", "Progman", "WorkerW"] {
            assert!(
                is_converter_drag_source(Some(class), Some("explorer"), false),
                "expected class {class} with explorer to match"
            );
            assert!(
                is_converter_drag_source(Some(class), Some("explorer.exe"), false),
                "expected class {class} with explorer.exe to match"
            );
            assert!(is_converter_drag_source(Some(class), None, false));
        }
        assert!(is_converter_drag_source(
            Some("SHELLDLL_DefView"),
            Some("explorer"),
            false
        ));
        assert!(is_converter_drag_source(
            Some("QWidget"),
            Some("dopus"),
            false
        ));

        for proc_name in [
            "Files",
            "Files.exe",
            "dopus",
            "dopus.exe",
            "TOTALCMD64",
            "TOTALCMD64.EXE",
            "TOTALCMD",
            "XYplorer",
            "OneCommander",
            "Q-Dir",
            "FreeCommander",
            "FPilot",
            "xplorer2_64",
            "rustyfiles",
        ] {
            assert!(
                is_converter_drag_source(None, Some(proc_name), false),
                "expected file manager {proc_name} to match"
            );
        }

        for browser in [
            "chrome",
            "chrome.exe",
            "msedge",
            "msedge.exe",
            "firefox",
            "firefox.exe",
            "brave",
            "brave.exe",
            "opera",
            "vivaldi",
            "arc",
        ] {
            assert!(
                !is_converter_drag_source(Some("Chrome_WidgetWin_1"), Some(browser), false),
                "expected browser {browser} to be rejected when disabled"
            );
            assert!(
                is_converter_drag_source(Some("Chrome_WidgetWin_1"), Some(browser), true),
                "expected browser {browser} to match when enabled"
            );
        }

        assert!(!is_converter_drag_source(None, None, true));
        assert!(!is_converter_drag_source(None, Some("explorer"), true));
        assert!(!is_converter_drag_source(
            None,
            Some("explorer.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("#32770"),
            Some("explorer.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Notepad"),
            Some("notepad.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Chrome_WidgetWin_1"),
            Some("Code.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Shell_TrayWnd"),
            Some("explorer"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Shell_TrayWnd"),
            Some("explorer.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Shell_SecondaryTrayWnd"),
            Some("explorer"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("NotifyIconOverflowWindow"),
            Some("explorer"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("WorkerW"),
            Some("customapp"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("WorkerW"),
            Some("customapp.exe"),
            true
        ));
        assert!(!is_converter_drag_source(Some("WorkerW"), Some(""), true));
        assert!(!is_converter_drag_source(
            Some("CabinetWClass"),
            Some("customapp"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("SHELLDLL_DefView"),
            Some("customapp"),
            true
        ));
    }

    #[test]
    fn should_disarm_normal_drag_prevents_mid_drag_modifier_hijack() {
        for trigger in [
            ConverterTriggerKey::Ctrl,
            ConverterTriggerKey::Alt,
            ConverterTriggerKey::Shift,
        ] {
            // Below threshold: do not disarm yet
            assert!(!should_disarm_normal_drag(trigger, false, 15, 4));
            assert!(!should_disarm_normal_drag(trigger, false, -1, 4));
            // At/past threshold without modifier held: disarm normal OS drag
            assert!(should_disarm_normal_drag(trigger, false, 16, 4));
            assert!(should_disarm_normal_drag(trigger, false, 64, 4));
            // With modifier held: stay armed
            assert!(!should_disarm_normal_drag(trigger, true, 16, 4));
        }
        // RightDrag relies on mouse button rather than keyboard modifier
        assert!(!should_disarm_normal_drag(
            ConverterTriggerKey::RightDrag,
            false,
            100,
            4
        ));
        assert!(!should_disarm_normal_drag(
            ConverterTriggerKey::RightDrag,
            true,
            100,
            4
        ));
    }

    #[test]
    fn cancelled_converter_session_is_never_resurrected() {
        assert_eq!(
            evaluate_converter_show_session(0, 1, true, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert_eq!(
            evaluate_converter_show_session(1, 2, true, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, false, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, true, true, false),
            ConverterShowAction::CancelAndBail
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, true, false, true),
            ConverterShowAction::CancelAndBail
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, true, false, false),
            ConverterShowAction::Proceed
        );

        let s1 = prepare_converter_overlay_open();
        assert!(CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s1);

        // Simulate Esc / button release cancelling s1 before show_overlay_for_converter runs
        set_converter_overlay_open(false);
        assert_eq!(
            check_converter_show_session(s1, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert!(!CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s1);

        // Blocking on radial menu or splash clears CONVERTER_OVERLAY_OPEN for the current session
        let s2 = prepare_converter_overlay_open();
        assert!(CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(
            check_converter_show_session(s2, true, false),
            ConverterShowAction::CancelAndBail
        );
        assert!(!CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s2);

        let s3 = prepare_converter_overlay_open();
        assert_eq!(
            check_converter_show_session(s3, false, true),
            ConverterShowAction::CancelAndBail
        );
        assert!(!CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));

        // Older session check must never deactivate a newer active session
        let s4 = prepare_converter_overlay_open();
        assert_eq!(
            check_converter_show_session(s3, true, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert!(CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s4);
        set_converter_overlay_open(false);
    }

    #[test]
    fn converter_trigger_key_and_url_helpers_parse_cleanly() {
        assert_eq!(ConverterTriggerKey::parse("ctrl"), ConverterTriggerKey::Ctrl);
        assert_eq!(ConverterTriggerKey::parse("ALT"), ConverterTriggerKey::Alt);
        assert_eq!(ConverterTriggerKey::parse("Shift"), ConverterTriggerKey::Shift);
        assert_eq!(
            ConverterTriggerKey::parse("right-drag"),
            ConverterTriggerKey::RightDrag
        );
        assert_eq!(ConverterTriggerKey::parse("unknown"), ConverterTriggerKey::Ctrl);

        assert_eq!(
            parse_url_lines("https://example.com/a.png\r\nhttp://localhost:8080/f.pdf\nnot a url\nhttps://example.com/a.png"),
            vec![
                "https://example.com/a.png".to_string(),
                "http://localhost:8080/f.pdf".to_string(),
            ]
        );
        assert!(parse_url_lines("plain selected text").is_empty());
        assert!(is_supported_drag_url("file:///C:/Temp/photo.png"));
        assert!(!is_supported_drag_url("https://"));
    }

    #[test]
    fn converter_progress_rect_hit_tests_bounds() {
        assert!(!rect_contains_point(None, 50.0, 50.0));
        assert!(!rect_contains_point(Some((10.0, 20.0, 0.0, 40.0)), 10.0, 25.0));
        assert!(!rect_contains_point(Some((10.0, 20.0, 100.0, -5.0)), 20.0, 18.0));

        let rect = Some((100.0, 200.0, 276.0, 64.0));
        assert!(rect_contains_point(rect, 100.0, 200.0));
        assert!(rect_contains_point(rect, 376.0, 264.0));
        assert!(rect_contains_point(rect, 240.0, 232.0));
        assert!(!rect_contains_point(rect, 99.9, 232.0));
        assert!(!rect_contains_point(rect, 376.1, 232.0));
        assert!(!rect_contains_point(rect, 240.0, 199.9));
        assert!(!rect_contains_point(rect, 240.0, 264.1));
        assert!(!rect_contains_point(rect, f64::NAN, 232.0));

        converter_set_progress_rect(120.0, 340.0, 260.0, 60.0);
        assert!(has_converter_progress_rect());
        assert!(is_point_in_converter_progress_rect(150.0, 360.0));
        assert!(!is_point_in_converter_progress_rect(10.0, 10.0));

        converter_clear_progress_rect();
        assert!(!has_converter_progress_rect());
        assert!(!is_point_in_converter_progress_rect(150.0, 360.0));
    }

    #[test]
    fn converter_state_round_trips_atomically_and_caps_recent_at_50() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_state_rt_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let paths = converter_paths_from_root(base.clone());

        let mut recent = Vec::with_capacity(65);
        for idx in 0..65usize {
            recent.push(RecentConversion {
                id: format!("rec-{idx}"),
                source_path: format!(r"C:\Temp\photo_{idx}.png"),
                source_name: format!("photo_{idx}.png"),
                source_ext: "png".to_string(),
                output_path: format!(r"C:\Temp\photo_{idx}.webp"),
                output_format: "webp".to_string(),
                timestamp_ms: 1_700_000_000_000 + (idx as u64) * 1000,
                thumbnail_data_url: None,
                status: "done".to_string(),
            });
        }

        let mut state = ConverterState {
            profiles: vec![ToolbarProfileState {
                id: "images".to_string(),
                category: "image".to_string(),
                label: "Images".to_string(),
                primary_ids: vec!["to-webp".to_string(), "to-png".to_string()],
                secondary_ids: vec!["tool-crop".to_string(), "zip-all".to_string()],
            }],
            presets: vec![ConverterPresetConfig {
                id: "custom-webp-80".to_string(),
                name: "WebP 80".to_string(),
                target_format: "webp".to_string(),
                quality: Some(80),
                pages: None,
                split_every: None,
                split_parts: None,
                conflict: Some("overwrite".to_string()),
                keep_dates: Some(true),
                zip: Some(false),
                iso_filesystem: None,
                iso_label: None,
            }],
            recent,
            watch_rules: vec![WatchRule {
                id: "watch-1".to_string(),
                folder: r"C:\Watch".to_string(),
                target_format: "webp".to_string(),
                preset_id: None,
                output_folder: r"C:\Out".to_string(),
                recursive: true,
                move_originals: false,
                keep_dates: true,
                enabled: false,
            }],
        };

        save_converter_state_atomic(&paths, &mut state).expect("atomic save should succeed");
        assert!(paths.state_file.is_file());

        let entries: Vec<String> = std::fs::read_dir(&paths.root)
            .expect("read root dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["state.json".to_string()]);

        let loaded = load_converter_state(&paths).expect("reload should succeed");
        assert_eq!(loaded.profiles, state.profiles);
        assert_eq!(loaded.presets, state.presets);
        assert_eq!(loaded.watch_rules, state.watch_rules);
        assert_eq!(loaded.recent.len(), 50);
        assert_eq!(loaded.recent[0].id, "rec-64");
        assert_eq!(loaded.recent[49].id, "rec-15");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn converter_state_loads_default_when_missing_or_corrupt() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_state_missing_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let paths = converter_paths_from_root(base.clone());

        let missing = load_converter_state(&paths).expect("missing file returns default state");
        assert_eq!(missing, ConverterState::default());

        std::fs::create_dir_all(&paths.root).unwrap();
        std::fs::write(&paths.state_file, "{ corrupt json !!!").unwrap();
        let err = load_converter_state(&paths).unwrap_err();
        assert!(
            err.contains("STATE_CORRUPT") || err.to_lowercase().contains("parse"),
            "expected clear parse error, got: {err}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn generate_thumbnail_data_url_resizes_image_to_64px_or_less() {
        use base64::Engine;

        let base = std::env::temp_dir().join(format!(
            "zenith_converter_thumb_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let img_path = base.join("wide.png");
        let img = image::RgbaImage::from_pixel(200, 100, image::Rgba([255, 80, 40, 255]));
        img.save(&img_path).unwrap();

        let data_url =
            generate_thumbnail_data_url(&img_path).expect("thumbnail data url for png");
        let b64 = data_url
            .strip_prefix("data:image/png;base64,")
            .expect("png data url prefix");
        let decoded_bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("valid base64");
        let thumb = image::load_from_memory(&decoded_bytes).expect("valid png bytes");
        assert!(thumb.width() <= 64 && thumb.height() <= 64);
        assert_eq!((thumb.width(), thumb.height()), (64, 32));

        let txt_path = base.join("not-an-image.txt");
        std::fs::write(&txt_path, b"hello").unwrap();
        assert_eq!(generate_thumbnail_data_url(&txt_path), None);
        assert_eq!(generate_thumbnail_data_url(&base.join("missing.png")), None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn crop_image_region_clamps_bounds() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_crop_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let img_path = base.join("sample.png");
        let img = image::RgbaImage::from_pixel(100, 80, image::Rgba([40, 140, 240, 255]));
        img.save(&img_path).unwrap();

        let clamped = clamp_crop_box(
            &CropBox {
                x: 90,
                y: 70,
                width: 50,
                height: 40,
                ref_width: None,
                ref_height: None,
            },
            100,
            80,
        )
        .expect("out-of-bounds crop should clamp within image");
        assert_eq!(clamped, (90, 70, 10, 10));

        assert!(
            clamp_crop_box(
                &CropBox {
                    x: 10,
                    y: 10,
                    width: 0,
                    height: 20,
                    ref_width: None,
                    ref_height: None,
                },
                100,
                80,
            )
            .is_err(),
            "zero width crop must be rejected"
        );
        assert!(
            clamp_crop_box(
                &CropBox {
                    x: 10,
                    y: 10,
                    width: 20,
                    height: 0,
                    ref_width: None,
                    ref_height: None,
                },
                100,
                80,
            )
            .is_err(),
            "zero height crop must be rejected"
        );
        assert!(
            clamp_crop_box(
                &CropBox {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                    ref_width: None,
                    ref_height: None,
                },
                0,
                80,
            )
            .is_err(),
            "zero-dimension source image must be rejected"
        );

        let temp_dir = base.join("out");
        let out_png = crop_image_to_temp_png(
            &img_path,
            &CropBox {
                x: 90,
                y: 70,
                width: 50,
                height: 40,
                ref_width: None,
                ref_height: None,
            },
            &temp_dir,
        )
        .expect("crop_image_to_temp_png should succeed");
        assert!(out_png.is_file());
        let cropped = image::open(&out_png).expect("cropped png should be readable");
        assert_eq!((cropped.width(), cropped.height()), (10, 10));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn crop_image_to_temp_png_handles_same_stem_without_collision() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_crop_collision_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dir_a = base.join("folder_a");
        let dir_b = base.join("folder_b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let src_a = dir_a.join("photo.png");
        let src_b = dir_b.join("photo.png");
        image::RgbaImage::from_pixel(60, 60, image::Rgba([255, 0, 0, 255]))
            .save(&src_a)
            .unwrap();
        image::RgbaImage::from_pixel(60, 60, image::Rgba([0, 255, 0, 255]))
            .save(&src_b)
            .unwrap();

        let crop = CropBox {
            x: 10,
            y: 10,
            width: 20,
            height: 20,
            ref_width: None,
            ref_height: None,
        };
        let temp_dir = base.join("temp");
        let out_0 = crop_image_to_temp_png(&src_a, &crop, &temp_dir.join("item_0")).unwrap();
        let out_1 = crop_image_to_temp_png(&src_b, &crop, &temp_dir.join("item_1")).unwrap();
        assert_ne!(out_0, out_1);
        assert_eq!(out_0.file_name().and_then(|s| s.to_str()), Some("photo.png"));
        assert_eq!(out_1.file_name().and_then(|s| s.to_str()), Some("photo.png"));

        // Also verify calling twice with the exact same temp_dir preserves the stem via subfolder.
        let dup_dir = base.join("same_temp");
        let dup_0 = crop_image_to_temp_png(&src_a, &crop, &dup_dir).unwrap();
        let dup_1 = crop_image_to_temp_png(&src_b, &crop, &dup_dir).unwrap();
        assert_ne!(dup_0, dup_1);
        assert_eq!(dup_0.file_name().and_then(|s| s.to_str()), Some("photo.png"));
        assert_eq!(dup_1.file_name().and_then(|s| s.to_str()), Some("photo.png"));
        assert_eq!(
            image::open(&dup_0).unwrap().to_rgba8().get_pixel(0, 0),
            &image::Rgba([255, 0, 0, 255])
        );
        assert_eq!(
            image::open(&dup_1).unwrap().to_rgba8().get_pixel(0, 0),
            &image::Rgba([0, 255, 0, 255])
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn crop_image_region_scales_proportionally_for_ref_dimensions() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_crop_scale_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let ref_crop = CropBox {
            x: 1000,
            y: 600,
            width: 2000,
            height: 1500,
            ref_width: Some(4000),
            ref_height: Some(3000),
        };
        let scaled = clamp_crop_box(&ref_crop, 800, 600)
            .expect("proportional crop from 4000x3000 onto 800x600 must succeed");
        assert_eq!(scaled, (200, 120, 400, 300));

        let small_img_path = base.join("small.png");
        image::RgbaImage::from_pixel(800, 600, image::Rgba([30, 90, 180, 255]))
            .save(&small_img_path)
            .unwrap();
        let cropped_path = crop_image_to_temp_png(&small_img_path, &ref_crop, &base.join("out"))
            .expect("crop_image_to_temp_png should scale ref crop cleanly");
        let cropped = image::open(&cropped_path).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (400, 300));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn load_image_preview_sync_resizes_large_images_and_keeps_original_dims() {
        use base64::Engine;

        let base = std::env::temp_dir().join(format!(
            "zenith_converter_preview_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let img_path = base.join("large.png");
        let img = image::RgbaImage::from_pixel(1600, 800, image::Rgba([10, 200, 120, 255]));
        img.save(&img_path).unwrap();

        let payload = load_image_preview_sync(&img_path).expect("preview payload should succeed");
        assert_eq!((payload.width, payload.height), (1600, 800));
        let b64 = payload
            .data_url
            .strip_prefix("data:image/png;base64,")
            .expect("png data url prefix");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("valid base64");
        let preview_img = image::load_from_memory(&bytes).expect("valid png bytes");
        assert_eq!((preview_img.width(), preview_img.height()), (1280, 640));

        // Ensure ConvertRequest remains backward compatible without `crop`.
        let legacy_json = r#"{"job_id":"j1","inputs":["a.png"],"to":"webp"}"#;
        let parsed: ConvertRequest =
            serde_json::from_str(legacy_json).expect("legacy ConvertRequest without crop");
        assert_eq!(parsed.crop, None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_browser_drop_payload_extracts_img_and_rejects_unsafe() {
        let cf_html = concat!(
            "Version:0.9\r\n",
            "StartHTML:0000000105\r\n",
            "EndHTML:0000000216\r\n",
            "StartFragment:0000000139\r\n",
            "EndFragment:0000000182\r\n",
            "<html><body>\r\n",
            "<!--StartFragment--><img src=\"https://cdn.example.com/pic.png\"><!--EndFragment-->\r\n",
            "</body></html>"
        );
        assert_eq!(
            parse_browser_drop_payload(Some(cf_html), None),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://cdn.example.com/pic.png".to_string(),
                suggested_name: "pic.png".to_string(),
            })
        );

        let relative_cf_html = concat!(
            "Version:0.9\r\n",
            "StartHTML:0000000149\r\n",
            "EndHTML:0000000213\r\n",
            "StartFragment:0000000163\r\n",
            "EndFragment:0000000197\r\n",
            "SourceURL:https://cdn.example.com/gallery/\r\n",
            "<html><body>\r\n",
            "<img src=\"/media/hero.webp?w=800\">\r\n",
            "</body></html>"
        );
        assert_eq!(
            parse_browser_drop_payload(Some(relative_cf_html), None),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://cdn.example.com/media/hero.webp?w=800".to_string(),
                suggested_name: "hero.webp".to_string(),
            })
        );

        let escaped_img = r#"<img src="https://cdn.example.com/pic.png?w=800&amp;q=90">"#;
        assert_eq!(
            parse_browser_drop_payload(Some(escaped_img), Some("https://example.com/article.html")),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://cdn.example.com/pic.png?w=800&q=90".to_string(),
                suggested_name: "pic.png".to_string(),
            })
        );

        let wrapped_pdf = r#"<a href="https://example.com/report.pdf"><img src="https://cdn.example.com/thumb.png"></a>"#;
        assert_eq!(
            parse_browser_drop_payload(Some(wrapped_pdf), Some("https://example.com/report.pdf")),
            Some(BrowserDragSource::RemoteFileUrl {
                url: "https://example.com/report.pdf".to_string(),
                suggested_name: "report.pdf".to_string(),
            })
        );

        let data_uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        assert_eq!(
            parse_browser_drop_payload(None, Some(data_uri)),
            Some(BrowserDragSource::ImageDataUri {
                mime: "image/png".to_string(),
                raw_uri: data_uri.to_string(),
                suggested_name: "image.png".to_string(),
            })
        );

        assert_eq!(
            parse_browser_drop_payload(None, Some("https://example.com/report.pdf")),
            Some(BrowserDragSource::RemoteFileUrl {
                url: "https://example.com/report.pdf".to_string(),
                suggested_name: "report.pdf".to_string(),
            })
        );

        let prose_html = "<p>First paragraph of selected article text.</p><p>Second paragraph with <img src=\"https://cdn.example.com/icon.png\"> inline.</p>";
        assert_eq!(parse_browser_drop_payload(Some(prose_html), None), None);

        assert_eq!(parse_browser_drop_payload(None, Some("javascript:alert(1)")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("vbscript:msgbox(1)")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("blob:https://example.com/1234")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("file:///C:/Windows/win.ini")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("https://example.com/setup.exe")), None);
        assert_eq!(
            parse_browser_drop_payload(Some(r#"<img src="https://example.com/setup.exe">"#), None),
            None
        );
    }

    #[test]
    fn sanitize_download_filename_strips_traversal_and_reserved() {
        let con_clean = sanitize_download_filename(r"../../evil\..\CON.png", "png");
        assert!(!con_clean.contains('/'));
        assert!(!con_clean.contains('\\'));
        assert!(!con_clean.contains(".."));
        assert!(!con_clean.eq_ignore_ascii_case("CON.png"));
        assert!(con_clean.ends_with(".png"));

        let nul_clean = sanitize_download_filename("NUL", "pdf");
        assert!(!nul_clean.eq_ignore_ascii_case("NUL.pdf"));
        assert!(nul_clean.ends_with(".pdf"));

        let chars_clean = sanitize_download_filename(r#"bad<name>:with"chars|?*here.jpg"#, "png");
        assert!(!chars_clean.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')));
        assert!(chars_clean.ends_with(".jpg"));

        let fallback = sanitize_download_filename("../../", "webp");
        assert!(!fallback.is_empty());
        assert!(!fallback.contains(".."));
        assert!(fallback.ends_with(".webp"));

        let long_name = format!("{}.png", "a".repeat(300));
        let truncated = sanitize_download_filename(&long_name, "png");
        assert!(truncated.len() <= 160);
        assert!(truncated.ends_with(".png"));
    }

    #[test]
    fn is_local_network_ip_blocks_private_loopback_and_mapped_v6() {
        use std::net::IpAddr;

        for raw in [
            "127.0.0.1",
            "0.0.0.0",
            "10.0.0.5",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fc00::1",
            "ff02::1",
            "64:ff9b::127.0.0.1",
            "64:ff9b:1::1",
        ] {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(is_local_network_ip(ip), "expected local/blocked IP: {raw}");
        }

        for raw in ["93.184.216.34", "1.1.1.1", "2606:2800:220:1:248:1893:25c8:1946"] {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(!is_local_network_ip(ip), "expected public IP: {raw}");
        }

        assert!(is_local_hostname("localhost"));
        assert!(is_local_hostname("sub.localhost."));
        assert!(is_local_hostname("printer.local"));
        assert!(is_local_hostname("router.home.arpa"));
        assert!(is_local_hostname("api.internal"));
        assert!(!is_local_hostname("example.com"));
        assert!(!is_local_hostname("cdn.example.com"));
    }

    #[test]
    fn browser_asset_helpers_infer_magic_mime_and_block_executables() {
        assert_eq!(
            infer_extension_from_magic_bytes(b"\x89PNG\r\n\x1a\nrest"),
            Some("png")
        );
        assert_eq!(
            infer_extension_from_magic_bytes(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("jpg")
        );
        assert_eq!(
            infer_extension_from_magic_bytes(b"RIFF\x00\x00\x00\x00WEBP"),
            Some("webp")
        );
        assert_eq!(infer_extension_from_magic_bytes(b"%PDF-1.7"), Some("pdf"));
        assert!(is_executable_magic_bytes(b"MZ\x90\x00"));
        assert!(!is_executable_magic_bytes(b"BM\x00\x00"));

        assert_eq!(
            parse_content_disposition_filename(r#"attachment; filename="quarterly%20report.pdf""#),
            Some("quarterly report.pdf".to_string())
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename*=UTF-8''my%20photo.webp"),
            Some("my photo.webp".to_string())
        );

        let data_uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let (mime, bytes, ext) = parse_data_image_uri(data_uri).expect("valid data png");
        assert_eq!(mime, "image/png");
        assert_eq!(ext, "png");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        assert!(parse_data_image_uri("data:text/html;base64,PHNjcmlwdD4=").is_none());
        assert!(parse_data_image_uri("data:image/png;base64,TVqQAAMAAAAEAAAA").is_none());
    }

    #[test]
    fn build_watch_args_covers_flags_and_custom_output() {
        let rule = WatchRule {
            id: "w1".to_string(),
            folder: r"D:\Inbox".to_string(),
            target_format: "pdf".to_string(),
            preset_id: None,
            output_folder: r"D:\Out".to_string(),
            recursive: true,
            move_originals: true,
            keep_dates: true,
            enabled: true,
        };
        assert_eq!(
            build_watch_args(&rule),
            vec![
                "watch",
                r"D:\Inbox",
                "--to",
                "pdf",
                "-o",
                r"D:\Out",
                "-r",
                "--move-originals",
                "--keep-dates",
                "--json",
            ]
        );

        let preset_rule = WatchRule {
            id: "w2".to_string(),
            folder: r"D:\Photos".to_string(),
            target_format: "*".to_string(),
            preset_id: Some("compress-image".to_string()),
            output_folder: String::new(),
            recursive: false,
            move_originals: false,
            keep_dates: false,
            enabled: true,
        };
        assert_eq!(
            build_watch_args(&preset_rule),
            vec![
                "watch",
                r"D:\Photos",
                "--preset",
                "compress-image",
                "--json",
            ]
        );
    }

    #[test]
    fn parse_watch_stdout_line_parses_started_file_stopped() {
        assert_eq!(
            parse_watch_stdout_line(
                r#"{"event":"started","folder":"D:\\Inbox","preset":"PDF","target":"pdf","outputFolder":"D:\\Out"}"#
            ),
            Some(WatchStdoutEvent::Started {
                folder: r"D:\Inbox".to_string(),
                target: "pdf".to_string(),
                output_folder: r"D:\Out".to_string(),
            })
        );
        assert_eq!(
            parse_watch_stdout_line(
                r#"{"event":"file","source":"a.png","outputs":["a.pdf"],"state":"Done"}"#
            ),
            Some(WatchStdoutEvent::FileDone(ConvertedFileItem {
                source: "a.png".to_string(),
                state: "Done".to_string(),
                outputs: vec!["a.pdf".to_string()],
                error: None,
                error_key: None,
                missing_engine: None,
            }))
        );
        assert_eq!(
            parse_watch_stdout_line(r#"{"event":"stopped"}"#),
            Some(WatchStdoutEvent::Stopped)
        );
        assert_eq!(parse_watch_stdout_line("Watching D:\\Inbox..."), None);
        assert_eq!(parse_watch_stdout_line("   "), None);
        assert_eq!(parse_watch_stdout_line("{not-json"), None);
    }

    #[test]
    fn parse_convert_cli_args_extracts_paths_after_flag() {
        assert_eq!(
            parse_convert_cli_args(vec![
                "Zenith.exe".to_string(),
                "--convert".to_string(),
                r"C:\a.png".to_string(),
                r"D:\b.docx".to_string(),
            ]),
            vec![r"C:\a.png".to_string(), r"D:\b.docx".to_string()]
        );
        assert_eq!(
            parse_convert_cli_args(vec![
                "Zenith.exe".to_string(),
                "--convert".to_string(),
                "".to_string(),
                "--self-flag".to_string(),
                r"C:\c.webp".to_string(),
            ]),
            vec![r"C:\c.webp".to_string()]
        );
        assert!(parse_convert_cli_args(vec!["Zenith.exe".to_string()]).is_empty());
    }

    #[test]
    fn build_watch_args_for_spawn_resolves_custom_preset_and_overrides() {
        let custom_preset = ConverterPresetConfig {
            id: "custom-1700000".to_string(),
            name: "WebP 75".to_string(),
            target_format: ".WEBP".to_string(),
            quality: Some(75),
            pages: Some("1-3".to_string()),
            split_every: None,
            split_parts: None,
            conflict: Some("overwrite".to_string()),
            keep_dates: Some(true),
            zip: Some(true),
            iso_filesystem: None,
            iso_label: None,
        };
        let rule = WatchRule {
            id: "w-custom".to_string(),
            folder: r"D:\Drop".to_string(),
            target_format: "webp".to_string(),
            preset_id: Some("custom-1700000".to_string()),
            output_folder: r"D:\DropOut".to_string(),
            recursive: true,
            move_originals: false,
            keep_dates: false,
            enabled: true,
        };
        assert_eq!(
            build_watch_args_for_spawn(&rule, &[custom_preset]),
            vec![
                "watch",
                r"D:\Drop",
                "--to",
                "webp",
                "-o",
                r"D:\DropOut",
                "-r",
                "-q",
                "75",
                "--pages",
                "1-3",
                "--overwrite",
                "--zip",
                "--keep-dates",
                "--json",
            ]
        );
    }

    #[test]
    fn parse_watch_stdout_line_handles_missing_engine_and_bom() {
        let line = "\u{feff}{\"event\":\"file\",\"source\":\"clip.mp4\",\"outputs\":[],\"state\":\"Failed\",\"error\":\"No route\",\"errorKey\":\"error.no_route\",\"needsEngines\":[\"ffmpeg\"]}";
        assert_eq!(
            parse_watch_stdout_line(line),
            Some(WatchStdoutEvent::FileDone(ConvertedFileItem {
                source: "clip.mp4".to_string(),
                state: "Failed".to_string(),
                outputs: Vec::new(),
                error: Some("No route".to_string()),
                error_key: Some("error.no_route".to_string()),
                missing_engine: Some("ffmpeg".to_string()),
            }))
        );
    }

    #[test]
    fn parse_convert_cli_args_deduplicates_and_handles_case() {
        assert_eq!(
            parse_convert_cli_args(vec![
                "Zenith.exe".to_string(),
                "--CONVERT".to_string(),
                r"C:\photo.png".to_string(),
                r"C:\photo.png".to_string(),
                "-h".to_string(),
                r"D:\Docs".to_string(),
            ]),
            vec![r"C:\photo.png".to_string(), r"D:\Docs".to_string()]
        );
    }

    #[test]
    fn normalize_directory_hints_and_build_convert_args_preserve_folders_and_roots() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "zenith_dir_hints_test_{}_{}",
            std::process::id(),
            nanos
        ));
        let dotted_dir = base.join("v1.0");
        let image_named_dir = base.join("backup.png");
        let regular_file = base.join("photo.png");

        std::fs::create_dir_all(&dotted_dir).unwrap();
        std::fs::create_dir_all(&image_named_dir).unwrap();
        std::fs::write(&regular_file, b"not-a-dir").unwrap();

        let dotted_raw = dotted_dir.to_string_lossy().to_string();
        let dotted_with_slash = format!("{dotted_raw}\\");
        let image_dir_raw = image_named_dir.to_string_lossy().to_string();
        let file_raw = regular_file.to_string_lossy().to_string();

        let normalized = normalize_directory_hints_for_ui(vec![
            dotted_raw.clone(),
            dotted_with_slash.clone(),
            image_dir_raw.clone(),
            file_raw.clone(),
        ]);
        assert_eq!(
            normalized,
            vec![
                dotted_with_slash.clone(),
                dotted_with_slash,
                format!("{image_dir_raw}\\"),
                file_raw.clone(),
            ]
        );

        let _ = std::fs::remove_dir_all(&base);

        let paths = test_paths();
        let req = ConvertRequest {
            job_id: "job-dir-trim".to_string(),
            inputs: vec![
                r"C:\Users\Dev\v1.0\".to_string(),
                r"C:\Users\Dev\backup.png\".to_string(),
                r"C:\".to_string(),
            ],
            to: "iso".to_string(),
            preset: Some("to-iso".to_string()),
            output_dir: Some(r"D:\Out\".to_string()),
            quality: None,
            pages: None,
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: None,
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&req, &paths),
            vec![
                "convert",
                r"C:\Users\Dev\v1.0",
                r"C:\Users\Dev\backup.png",
                r"C:\",
                "--preset",
                "to-iso",
                "-o",
                r"D:\Out",
                "--json",
            ]
        );
    }

    #[test]
    fn resolve_browser_download_filename_prefers_mime_and_magic_for_dynamic_endpoints() {
        let png_magic = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let jpg_magic = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        let zip_magic = b"PK\x03\x04\x14\x00\x00\x00";

        // Dynamic .php endpoint returning PNG MIME + magic bytes -> .png
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("image.php"),
                Some("php"),
                Some("image/png"),
                png_magic,
            )
            .unwrap(),
            "image.png"
        );

        // Dynamic .aspx endpoint with generic octet-stream MIME + PNG magic bytes -> .png
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("fetch.aspx"),
                Some("aspx"),
                Some("application/octet-stream"),
                png_magic,
            )
            .unwrap(),
            "fetch.png"
        );

        // Dynamic .cgi endpoint with no Content-Type + JPEG magic bytes -> .jpg
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("thumb.cgi"),
                Some("cgi"),
                None,
                jpg_magic,
            )
            .unwrap(),
            "thumb.jpg"
        );

        // Unknown non-media URL extension -> MIME wins over .v2
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("avatar.v2"),
                Some("v2"),
                Some("image/webp"),
                &[],
            )
            .unwrap(),
            "avatar.webp"
        );

        // Content-Disposition takes precedence when safe non-executable
        assert_eq!(
            resolve_browser_download_filename(
                Some("hero-banner.webp"),
                Some("image.php"),
                Some("php"),
                Some("image/png"),
                png_magic,
            )
            .unwrap(),
            "hero-banner.webp"
        );

        // Real document format (.docx) keeps .docx even though bytes start with PK zip header
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("report.docx"),
                Some("docx"),
                Some("application/zip"),
                zip_magic,
            )
            .unwrap(),
            "report.docx"
        );

        // Blocked executable extensions remain blocked unconditionally
        assert!(resolve_browser_download_filename(
            Some("payload.ps1"),
            Some("image.png"),
            Some("png"),
            Some("image/png"),
            png_magic,
        )
        .is_err());
        assert!(resolve_browser_download_filename(
            None,
            Some("setup.exe"),
            Some("exe"),
            Some("application/octet-stream"),
            &[],
        )
        .is_err());

        // Dynamic <img src=".../image.php?id=123"> drag suggestion falls back to .png instead of .php
        assert_eq!(
            parse_browser_drop_payload(
                Some(r#"<img src="https://example.com/image.php?id=123">"#),
                None,
            ),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://example.com/image.php?id=123".to_string(),
                suggested_name: "image.png".to_string(),
            })
        );
    }

    #[test]
    fn merge_cli_batch_paths_coalesces_and_deduplicates_across_case_and_slashes() {
        let mut acc = vec![r"C:\Photos\a.png".to_string()];
        merge_cli_batch_paths(
            &mut acc,
            vec![
                "c:/photos/a.png".to_string(),
                r"  C:\Photos\b.jpg  ".to_string(),
                "".to_string(),
                r"D:\Folder\".to_string(),
            ],
        );
        merge_cli_batch_paths(&mut acc, vec![r"d:\folder".to_string(), r"C:\Photos\c.webp".to_string()]);
        assert_eq!(
            acc,
            vec![
                r"C:\Photos\a.png".to_string(),
                r"C:\Photos\b.jpg".to_string(),
                r"D:\Folder\".to_string(),
                r"C:\Photos\c.webp".to_string(),
            ]
        );
    }

    #[test]
    fn converter_flip_key_parse_and_vk_resolution() {
        assert_eq!(ConverterFlipKey::parse("trigger"), ConverterFlipKey::Trigger);
        assert_eq!(ConverterFlipKey::parse("TAB"), ConverterFlipKey::Tab);
        assert_eq!(ConverterFlipKey::parse("space"), ConverterFlipKey::Space);
        assert_eq!(ConverterFlipKey::parse("ctrl"), ConverterFlipKey::Ctrl);
        assert_eq!(ConverterFlipKey::parse("alt"), ConverterFlipKey::Alt);
        assert_eq!(ConverterFlipKey::parse("shift"), ConverterFlipKey::Shift);
        assert_eq!(ConverterFlipKey::parse("right-click"), ConverterFlipKey::RightClick);
        assert_eq!(ConverterFlipKey::parse("off"), ConverterFlipKey::Off);
        assert_eq!(ConverterFlipKey::parse("unknown"), ConverterFlipKey::Trigger);

        assert_eq!(
            resolve_effective_flip_vk(ConverterFlipKey::Trigger, ConverterTriggerKey::Ctrl),
            Some(0x11)
        );
        assert_eq!(
            resolve_effective_flip_vk(ConverterFlipKey::Trigger, ConverterTriggerKey::Alt),
            Some(0x12)
        );
        assert_eq!(
            resolve_effective_flip_vk(ConverterFlipKey::Trigger, ConverterTriggerKey::Shift),
            Some(0x10)
        );
        assert_eq!(
            resolve_effective_flip_vk(ConverterFlipKey::Trigger, ConverterTriggerKey::RightDrag),
            Some(0x09)
        );
        assert_eq!(
            resolve_effective_flip_vk(ConverterFlipKey::RightClick, ConverterTriggerKey::Ctrl),
            None
        );
        assert_eq!(
            resolve_effective_flip_vk(ConverterFlipKey::Off, ConverterTriggerKey::Ctrl),
            None
        );

        assert!(vk_matches_flip_target(0xA2, 0x11));
        assert!(vk_matches_flip_target(0xA3, 0x11));
        assert!(!vk_matches_flip_target(0xA4, 0x11));
        assert!(vk_matches_flip_target(0xA4, 0x12));
        assert!(vk_matches_flip_target(0xA0, 0x10));
        assert!(vk_matches_flip_target(0x09, 0x09));
    }

    #[test]
    fn converter_flip_key_state_machine_requires_release_then_flips_without_repeat() {
        // Case 1: Opened while trigger key (e.g. Ctrl) is still held down -> wait for release first.
        let mut wait_release = true;
        let mut held = true;

        // OS key-repeat while still holding initial Ctrl -> must not flip.
        assert!(!step_converter_flip_key(&mut wait_release, &mut held, true, false));
        // User releases Ctrl -> clears wait_release, does not flip yet.
        assert!(!step_converter_flip_key(&mut wait_release, &mut held, false, true));
        assert!(!wait_release);
        assert!(!held);

        // User taps Ctrl -> flips once!
        assert!(step_converter_flip_key(&mut wait_release, &mut held, true, false));
        // Auto-repeat while holding -> ignored.
        assert!(!step_converter_flip_key(&mut wait_release, &mut held, true, false));
        // Release -> resets held.
        assert!(!step_converter_flip_key(&mut wait_release, &mut held, false, true));
        // Second tap -> flips again!
        assert!(step_converter_flip_key(&mut wait_release, &mut held, true, false));

        // Case 2: Opened without key held -> first press flips immediately.
        let mut wait2 = false;
        let mut held2 = false;
        assert!(step_converter_flip_key(&mut wait2, &mut held2, true, false));
        assert!(!step_converter_flip_key(&mut wait2, &mut held2, true, false));
    }
