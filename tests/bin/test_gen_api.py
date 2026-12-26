import importlib.machinery
import importlib.util
import json
from pathlib import Path
from unittest import mock

GEN_API_PATH = Path(__file__).resolve().parents[2] / "bin" / "gen-api"

loader = importlib.machinery.SourceFileLoader("gen_api", str(GEN_API_PATH))
spec = importlib.util.spec_from_loader("gen_api", loader)
assert spec is not None
gen_api = importlib.util.module_from_spec(spec)
loader.exec_module(gen_api)


def write_command(tmp_path: Path, module: str, *names: str) -> None:
    """Write a core/commands/<module>.rs with one `#[app_command]` fn per name."""
    lines = []
    for name in names:
        lines.append("#[app_command]")
        lines.append("#[specta::specta]")
        lines.append(f"pub fn {name}() -> Result<(), String> {{ Ok(()) }}")
        lines.append("")
    (tmp_path / f"{module}.rs").write_text("\n".join(lines))


def test_scan_commands_skips_mod_rs(tmp_path: Path) -> None:
    write_command(tmp_path, "config", "get_config")
    (tmp_path / "mod.rs").write_text("pub mod config;")

    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        modules = gen_api.scan_commands()

    assert [m["name"] for m in modules] == ["config"]


def test_scan_commands_extracts_commands(tmp_path: Path) -> None:
    write_command(tmp_path, "config", "get_config", "create_config")

    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        modules = gen_api.scan_commands()

    assert modules == [
        {
            "name": "config",
            "commands": ["commands::config::get_config", "commands::config::create_config"],
        }
    ]


def test_scan_commands_ignores_non_command_fns(tmp_path: Path) -> None:
    (tmp_path / "config.rs").write_text(
        "#[app_command]\n#[specta::specta]\npub fn get_config() -> Result<(), String> { Ok(()) }\n"
        "pub fn helper() -> Result<(), String> { Ok(()) }\n"
    )

    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        modules = gen_api.scan_commands()

    assert modules[0]["commands"] == ["commands::config::get_config"]


def test_scan_commands_sorts_modules_alphabetically(tmp_path: Path) -> None:
    write_command(tmp_path, "db", "open_db")
    write_command(tmp_path, "auth", "set_password")
    write_command(tmp_path, "config", "get_config")

    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        modules = gen_api.scan_commands()

    assert [m["name"] for m in modules] == ["auth", "config", "db"]


def test_render_lib_rs_emits_handler_list() -> None:
    commands = ["commands::auth::set_password", "commands::config::get_config"]
    out = gen_api.render("lib.rs.tpl", all_commands=commands)

    assert ".invoke_handler(tauri::generate_handler![" in out
    assert "            commands::auth::set_password,\n" in out
    assert "            commands::config::get_config,\n" in out


def test_render_bindings_emits_export_fns() -> None:
    modules = [
        {"name": "auth", "commands": ["commands::auth::set_password"]},
        {"name": "config", "commands": ["commands::config::get_config"]},
    ]
    out = gen_api.render("bindings.rs.tpl", modules=modules)

    assert "pub fn export_auth() -> Result<(), Box<dyn std::error::Error>> {" in out
    assert "pub fn export_config() -> Result<(), Box<dyn std::error::Error>> {" in out
    assert "            commands::auth::set_password,\n" in out
    assert "    export_auth()?;\n" in out
    assert "    export_config()?;\n" in out


def test_regenerate_rust_writes_both_files(tmp_path: Path) -> None:
    write_command(tmp_path, "config", "get_config")
    lib_rs = tmp_path / "lib.rs"
    bindings_rs = tmp_path / "bindings.rs"

    with (
        mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path),
        mock.patch.object(gen_api, "LIB_RS", lib_rs),
        mock.patch.object(gen_api, "BINDINGS_RS", bindings_rs),
    ):
        gen_api.regenerate_rust()

    assert "commands::config::get_config" in lib_rs.read_text()
    assert "pub fn export_config()" in bindings_rs.read_text()


def test_resolve_targets_all_covers_whole_folder(tmp_path: Path) -> None:
    (tmp_path / "config.ts").touch()
    (tmp_path / "db.ts").touch()
    (tmp_path / "password.ts").touch()
    (tmp_path / "dialog.ts").touch()

    with mock.patch.object(gen_api, "API_DIR", tmp_path):
        targets = gen_api.resolve_targets(["all"])

    assert targets == [
        tmp_path / "config.ts",
        tmp_path / "db.ts",
        tmp_path / "dialog.ts",
        tmp_path / "password.ts",
    ]


def test_resolve_targets_single_module(tmp_path: Path) -> None:
    with mock.patch.object(gen_api, "API_DIR", tmp_path):
        targets = gen_api.resolve_targets(["db"])

    assert targets == [tmp_path / "db.ts"]


def test_resolve_targets_multiple_modules(tmp_path: Path) -> None:
    with mock.patch.object(gen_api, "API_DIR", tmp_path):
        targets = gen_api.resolve_targets(["config", "password"])

    assert targets == [tmp_path / "config.ts", tmp_path / "password.ts"]


def test_invalid_modules_accepts_all(tmp_path: Path) -> None:
    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        assert gen_api.invalid_modules(["all"]) == []


def test_invalid_modules_accepts_existing_command(tmp_path: Path) -> None:
    (tmp_path / "db.rs").touch()
    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        assert gen_api.invalid_modules(["db"]) == []


def test_invalid_modules_rejects_missing_command(tmp_path: Path) -> None:
    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        assert gen_api.invalid_modules(["bogus"]) == ["bogus"]


def test_invalid_modules_reports_only_missing(tmp_path: Path) -> None:
    (tmp_path / "config.rs").touch()
    with mock.patch.object(gen_api, "COMMANDS_DIR", tmp_path):
        assert gen_api.invalid_modules(["config", "bogus"]) == ["bogus"]


def test_generate_sets_env_and_runs_cargo(tmp_path: Path) -> None:
    with (
        mock.patch.object(gen_api, "ROOT", tmp_path),
        mock.patch.object(gen_api.subprocess, "run") as run,
    ):
        gen_api.generate("db")

    run.assert_called_once()
    args, kwargs = run.call_args
    assert args[0] == ["cargo", "test", "--test", "core", "regenerate_bindings"]
    assert kwargs["cwd"] == tmp_path
    assert kwargs["check"] is True
    assert kwargs["env"]["GEN_API_MODULE"] == "db"


def test_format_targets_runs_prettier_and_cargo_fmt_hooks(tmp_path: Path) -> None:
    target = tmp_path / "config.ts"
    target.touch()

    with (
        mock.patch.object(gen_api, "ROOT", tmp_path),
        mock.patch.object(gen_api.subprocess, "run") as run,
    ):
        gen_api.format_targets([target])

    # prettier (TS) and cargo-fmt (Rust) hooks, each run twice: a tolerate pass
    # (check=False) then a verify pass (check=True).
    assert run.call_count == 4
    prettier_tolerate, prettier_check, fmt_tolerate, fmt_check = run.call_args_list
    for call in (prettier_tolerate, prettier_check, fmt_tolerate, fmt_check):
        assert call.args[0][:4] == ["uv", "run", "pre-commit", "run"]
        assert call.kwargs["cwd"] == tmp_path

    prettier_args = [
        "uv",
        "run",
        "pre-commit",
        "run",
        "prettier",
        "--files",
        str(target),
    ]
    assert prettier_tolerate.args[0] == prettier_args
    assert prettier_tolerate.kwargs["check"] is False
    assert prettier_check.args[0] == prettier_args
    assert prettier_check.kwargs["check"] is True

    fmt_args = [
        "uv",
        "run",
        "pre-commit",
        "run",
        "cargo-fmt",
        "--files",
        str(gen_api.LIB_RS),
        str(gen_api.BINDINGS_RS),
    ]
    assert fmt_tolerate.args[0] == fmt_args
    assert fmt_tolerate.kwargs["check"] is False
    assert fmt_check.args[0] == fmt_args
    assert fmt_check.kwargs["check"] is True


def test_main_defaults_to_all(tmp_path: Path) -> None:
    (tmp_path / "config.ts").touch()
    (tmp_path / "db.ts").touch()
    (tmp_path / "password.ts").touch()

    with (
        mock.patch.object(gen_api, "API_DIR", tmp_path),
        mock.patch.object(gen_api, "ROOT", tmp_path),
        mock.patch.object(gen_api, "invalid_modules", return_value=[]),
        mock.patch.object(gen_api, "regenerate_rust") as regenerate_rust,
        mock.patch.object(gen_api, "generate") as generate,
        mock.patch.object(gen_api, "generate_constants", return_value=[]) as generate_constants,
        mock.patch.object(gen_api, "format_targets") as format_targets,
    ):
        assert gen_api.main([]) == 0

    regenerate_rust.assert_called_once()
    generate.assert_called_once_with("all")
    generate_constants.assert_called_once()
    format_targets.assert_called_once()


def test_main_regenerates_requested_modules(tmp_path: Path) -> None:
    with (
        mock.patch.object(gen_api, "API_DIR", tmp_path),
        mock.patch.object(gen_api, "ROOT", tmp_path),
        mock.patch.object(gen_api, "invalid_modules", return_value=[]),
        mock.patch.object(gen_api, "regenerate_rust") as regenerate_rust,
        mock.patch.object(gen_api, "generate") as generate,
        mock.patch.object(gen_api, "generate_constants", return_value=[]) as generate_constants,
        mock.patch.object(gen_api, "format_targets") as format_targets,
    ):
        assert gen_api.main(["config", "db"]) == 0

    regenerate_rust.assert_called_once()
    assert generate.call_args_list == [mock.call("config"), mock.call("db")]
    generate_constants.assert_not_called()
    format_targets.assert_called_once()


def test_main_rejects_unknown_module(tmp_path: Path) -> None:
    with (
        mock.patch.object(gen_api, "invalid_modules", return_value=["bogus"]),
        mock.patch.object(gen_api, "generate") as generate,
        mock.patch.object(gen_api, "format_targets") as format_targets,
    ):
        assert gen_api.main(["bogus"]) == 2

    generate.assert_not_called()
    format_targets.assert_not_called()


def test_main_constants_flag_alone(tmp_path: Path) -> None:
    with (
        mock.patch.object(gen_api, "ROOT", tmp_path),
        mock.patch.object(gen_api, "invalid_modules", return_value=[]),
        mock.patch.object(gen_api, "regenerate_rust") as regenerate_rust,
        mock.patch.object(gen_api, "generate") as generate,
        mock.patch.object(gen_api, "generate_constants", return_value=[]) as generate_constants,
        mock.patch.object(gen_api, "format_targets") as format_targets,
    ):
        assert gen_api.main(["--constants"]) == 0

    regenerate_rust.assert_called_once()
    generate.assert_not_called()
    generate_constants.assert_called_once()
    format_targets.assert_called_once()


def test_main_constants_flag_combined_with_modules(tmp_path: Path) -> None:
    with (
        mock.patch.object(gen_api, "ROOT", tmp_path),
        mock.patch.object(gen_api, "invalid_modules", return_value=[]),
        mock.patch.object(gen_api, "regenerate_rust"),
        mock.patch.object(gen_api, "generate") as generate,
        mock.patch.object(gen_api, "generate_constants", return_value=[]) as generate_constants,
        mock.patch.object(gen_api, "format_targets"),
    ):
        assert gen_api.main(["--constants", "config"]) == 0

    generate.assert_called_once_with("config")
    generate_constants.assert_called_once()


def test_generate_constants_renders_payloads_and_removes_stale(tmp_path: Path) -> None:
    export_dir = tmp_path / "export"
    constants_dir = tmp_path / "constants"
    export_dir.mkdir()
    constants_dir.mkdir()
    payload = {
        "module": "currency",
        "source": "core/models/currency.rs",
        "types_ts": 'export type Currency = "eur" | "usd";\n',
        "values": [{"name": "currencies", "ts_type": "Currency[]", "json": '["eur","usd"]'}],
    }
    stale = constants_dir / "old.ts"
    stale.write_text("// Generated by bin/gen-api from core/models/old.rs. Do not edit.\n")
    hand_written = constants_dir / "helpers.ts"
    hand_written.write_text("export const x = 1;\n")

    def fake_run(*args, **kwargs):
        # The real cargo test recreates the payloads after the export dir is cleared.
        export_dir.mkdir(exist_ok=True)
        (export_dir / "currency.json").write_text(json.dumps(payload))
        return mock.Mock(returncode=0)

    with (
        mock.patch.object(gen_api, "EXPORT_DIR", export_dir),
        mock.patch.object(gen_api, "CONSTANTS_DIR", constants_dir),
        mock.patch.object(gen_api, "ROOT", tmp_path),
        mock.patch.object(gen_api.subprocess, "run", side_effect=fake_run) as run,
    ):
        written = gen_api.generate_constants()

    assert written == [constants_dir / "currency.ts"]
    out = (constants_dir / "currency.ts").read_text()
    assert out.startswith("// Generated by bin/gen-api from core/models/currency.rs. Do not edit.")
    assert 'export type Currency = "eur" | "usd";' in out
    assert 'export const currencies: Currency[] = ["eur","usd"];' in out
    assert not stale.exists(), "stale generated file should be deleted"
    assert hand_written.exists(), "hand-written file must never be touched"

    args, kwargs = run.call_args
    assert args[0] == ["cargo", "test", "--test", "core", "export_constants"]
    assert kwargs["cwd"] == tmp_path
    assert kwargs["check"] is True
    assert kwargs["env"]["GEN_API_CONSTANTS_MODULE"] == "all"
