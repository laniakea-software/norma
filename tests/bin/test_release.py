import importlib.machinery
import importlib.util
from pathlib import Path
from typing import Protocol, cast, override
from unittest import mock

import pytest

RELEASE_PATH = Path(__file__).resolve().parents[2] / "bin" / "release"


class VersionProto(Protocol):
    """Structural type for the Version class in bin/release."""

    def __init__(self, value: str) -> None: ...
    def __gt__(self, other: VersionProto) -> bool: ...

    @override
    def __str__(self) -> str: ...


loader = importlib.machinery.SourceFileLoader("release", str(RELEASE_PATH))
spec = importlib.util.spec_from_loader("release", loader)
assert spec is not None
release = importlib.util.module_from_spec(spec)
loader.exec_module(release)

Version = cast(type[VersionProto], release.Version)


@pytest.mark.parametrize(
    ("a", "b", "expected"),
    [
        ("0.2.0", "0.1.0", True),
        ("0.1.1", "0.1.0", True),
        ("1.0.0", "0.1.0", True),
        ("0.10.0", "0.9.0", True),
        ("0.2.0-rc.1", "0.1.0", True),
        ("0.1.0", "0.1.0", False),
        ("0.0.9", "0.1.0", False),
        ("0.1.0", "0.2.0", False),
        ("0.1.0", "0.1.1", False),
    ],
)
def test_version_gt(a: str, b: str, expected: bool) -> None:
    assert (Version(a) > Version(b)) is expected


@pytest.mark.parametrize(
    "value",
    [
        "1.2.3",
        "0.0.1",
        "10.20.30",
        "1.2.3-rc.1",
        "1.2.3+build.5",
        "1.2.3-rc.1+build.5",
    ],
)
def test_version_parses(value: str) -> None:
    assert str(Version(value)) == value


@pytest.mark.parametrize(
    "value",
    ["1.2", "1", "1.2.3.4", "a.b.c", "1.2.x", "", "1..3"],
)
def test_version_rejects_invalid(value: str) -> None:
    with pytest.raises(ValueError):
        _ = Version(value)


def _cargo_toml(tmp_path: Path) -> Path:
    cargo = tmp_path / "Cargo.toml"
    cargo.write_text('[package]\nversion = "1.0.0"\n')
    return cargo


def test_main_success(tmp_path: Path) -> None:
    cargo = _cargo_toml(tmp_path)
    git_calls: list[tuple[str, ...]] = []

    def fake_git(*args: str) -> str:
        git_calls.append(args)
        return "main" if args[0] == "branch" else ""

    with (
        mock.patch.object(release, "ROOT", tmp_path),
        mock.patch.object(release.sys, "argv", ["bin/release", "1.1.0"]),
        mock.patch.object(release, "current_version", return_value=Version("1.0.0")),
        mock.patch.object(release, "git", side_effect=fake_git),
        mock.patch.object(release.subprocess, "run") as run,
    ):
        assert release.main() == 0

    assert git_calls == [
        ("branch", "--show-current"),
        ("add", "package.json", "package-lock.json", "Cargo.toml", "Cargo.lock"),
        ("commit", "-m", "release 1.1.0"),
        ("tag", "v1.1.0"),
    ]
    run.assert_called_once_with(
        ["npm", "version", "1.1.0", "--no-git-tag-version"],
        cwd=tmp_path,
        check=True,
    )
    assert 'version = "1.1.0"' in cargo.read_text()


def test_main_invalid_version(tmp_path: Path) -> None:
    with (
        mock.patch.object(release.sys, "argv", ["bin/release", "not-a-version"]),
        mock.patch.object(release, "git") as git,
    ):
        assert release.main() == 2
    git.assert_not_called()


def test_main_wrong_branch(tmp_path: Path) -> None:
    with (
        mock.patch.object(release.sys, "argv", ["bin/release", "1.1.0"]),
        mock.patch.object(release, "git", return_value="dev"),
        mock.patch.object(release.subprocess, "run") as run,
    ):
        assert release.main() == 2
    run.assert_not_called()


def test_main_version_not_greater(tmp_path: Path) -> None:
    with (
        mock.patch.object(release.sys, "argv", ["bin/release", "1.0.0"]),
        mock.patch.object(release, "git", return_value="main"),
        mock.patch.object(release, "current_version", return_value=Version("1.0.0")),
        mock.patch.object(release.subprocess, "run") as run,
    ):
        assert release.main() == 2
    run.assert_not_called()
