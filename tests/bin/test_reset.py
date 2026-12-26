import importlib.machinery
import importlib.util
import json
from pathlib import Path
from unittest import mock

import pytest

RESET_PATH = Path(__file__).resolve().parents[2] / "bin" / "reset"

loader = importlib.machinery.SourceFileLoader("reset", str(RESET_PATH))
spec = importlib.util.spec_from_loader("reset", loader)
assert spec is not None
reset = importlib.util.module_from_spec(spec)
loader.exec_module(reset)


def _write_config(config_dir: Path, db_path: Path) -> Path:
    """Write a valid dev config pointing at db_path; return the config path."""
    config = config_dir / "dev" / "config.json"
    config.parent.mkdir(parents=True, exist_ok=True)
    config.write_text(json.dumps({"db_path": str(db_path)}))
    return config


def test_config_path_uses_dev_env(tmp_path: Path) -> None:
    with mock.patch.object(reset, "app_config_dir", return_value=tmp_path):
        assert reset.config_path() == tmp_path / "dev" / "config.json"


def test_locate_returns_both_files(tmp_path: Path) -> None:
    db = tmp_path / "norma.db"
    db.write_bytes(b"sqlite")
    config = _write_config(tmp_path, db)

    assert reset.locate(config) == (config, db)


def test_locate_missing_config(tmp_path: Path) -> None:
    assert reset.locate(tmp_path / "dev" / "config.json") is None


def test_locate_missing_db(tmp_path: Path) -> None:
    config = _write_config(tmp_path, tmp_path / "missing.db")
    assert reset.locate(config) is None


def test_locate_corrupt_config(tmp_path: Path) -> None:
    config = tmp_path / "dev" / "config.json"
    config.parent.mkdir(parents=True)
    config.write_text("{not json")
    assert reset.locate(config) is None


def test_locate_missing_db_path_key(tmp_path: Path) -> None:
    config = tmp_path / "dev" / "config.json"
    config.parent.mkdir(parents=True)
    config.write_text(json.dumps({"language": "en"}))
    assert reset.locate(config) is None


def test_locate_non_string_db_path(tmp_path: Path) -> None:
    config = tmp_path / "dev" / "config.json"
    config.parent.mkdir(parents=True)
    config.write_text(json.dumps({"db_path": 42}))
    assert reset.locate(config) is None


@pytest.mark.parametrize(
    ("answer", "expected"),
    [
        ("y", True),
        ("Y", True),
        ("yes", True),
        ("YES", True),
        ("n", False),
        ("N", False),
        ("", False),
        ("maybe", False),
    ],
)
def test_confirm(answer: str, expected: bool) -> None:
    with mock.patch("builtins.input", return_value=answer):
        assert reset.confirm("Delete?") is expected


def test_main_deletes_both_files(tmp_path: Path) -> None:
    db = tmp_path / "norma.db"
    db.write_bytes(b"sqlite")
    config = _write_config(tmp_path, db)

    with (
        mock.patch.object(reset, "config_path", return_value=config),
        mock.patch.object(reset, "confirm", return_value=True),
    ):
        assert reset.main([]) == 0

    assert not config.exists()
    assert not db.exists()


def test_main_aborts_without_approval(tmp_path: Path) -> None:
    db = tmp_path / "norma.db"
    db.write_bytes(b"sqlite")
    config = _write_config(tmp_path, db)

    with (
        mock.patch.object(reset, "config_path", return_value=config),
        mock.patch.object(reset, "confirm", return_value=False),
    ):
        assert reset.main([]) == 1

    assert config.exists()
    assert db.exists()


def test_main_yes_flag_skips_prompt(tmp_path: Path) -> None:
    db = tmp_path / "norma.db"
    db.write_bytes(b"sqlite")
    config = _write_config(tmp_path, db)

    with (
        mock.patch.object(reset, "config_path", return_value=config),
        mock.patch.object(reset, "confirm") as confirm,
    ):
        assert reset.main(["--yes"]) == 0

    confirm.assert_not_called()
    assert not config.exists()
    assert not db.exists()


def test_main_nothing_to_delete(tmp_path: Path) -> None:
    config = tmp_path / "dev" / "config.json"
    with (
        mock.patch.object(reset, "config_path", return_value=config),
        mock.patch.object(reset, "confirm") as confirm,
    ):
        assert reset.main([]) == 1
    confirm.assert_not_called()
