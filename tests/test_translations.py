"""Every reason, error and translation key the code uses has a text, in every language."""

from __future__ import annotations

import json
from pathlib import Path
import re
from typing import Any

import pytest

COMPONENT = Path(__file__).parent.parent / "custom_components" / "wism"
GENERATED_SECTIONS = ("entity", "device")
STRINGS = json.loads((COMPONENT / "strings.json").read_text(encoding="utf-8"))

_REASON = re.compile(r'reason="([a-z_]+)"')
_ERROR = re.compile(r'\{"base": "([a-z_]+)"\}')
_TRANSLATION_KEY = re.compile(r'translation_key="([a-z_]+)"')


def _flows() -> tuple[str, str]:
    """The config flow's and the options flow's source."""
    source = (COMPONENT / "config_flow.py").read_text(encoding="utf-8")
    config, options = source.split("class WismOptionsFlow", 1)
    return config, options


def _keys(tree: dict[str, Any], prefix: str = "") -> set[str]:
    keys = set()
    for key, value in tree.items():
        keys.add(prefix + key)
        if isinstance(value, dict):
            keys |= _keys(value, f"{prefix}{key}.")
    return keys


def test_config_flow_reasons_and_errors() -> None:
    config, _ = _flows()
    # Reasons Home Assistant's helpers abort with on our behalf.
    reasons = set(_REASON.findall(config)) | {
        "already_configured",
        "reauth_successful",
        "reconfigure_successful",
    }
    assert reasons <= set(STRINGS["config"]["abort"])
    assert set(_ERROR.findall(config)) <= set(STRINGS["config"]["error"])


def test_options_flow_reasons() -> None:
    _, options = _flows()
    reasons = set(_REASON.findall(options))
    assert reasons <= set(STRINGS["options"].get("abort", {}))


def test_exception_and_issue_keys() -> None:
    used: set[str] = set()
    for module in COMPONENT.glob("*.py"):
        used |= set(_TRANSLATION_KEY.findall(module.read_text(encoding="utf-8")))
    assert used
    assert used <= set(STRINGS["exceptions"]) | set(STRINGS["issues"])


@pytest.mark.parametrize("language", ["en", "de"])
def test_translations_match_strings(language: str) -> None:
    translation = json.loads(
        (COMPONENT / "translations" / f"{language}.json").read_text(encoding="utf-8")
    )
    # Entity and device names are generated (tools/wism-translations).
    hand_written = {k: v for k, v in translation.items() if k not in GENERATED_SECTIONS}
    assert _keys(hand_written) == _keys(STRINGS)
    if language == "en":
        assert hand_written == STRINGS


def _translation(language: str) -> dict[str, Any]:
    path = COMPONENT / "translations" / f"{language}.json"
    return dict(json.loads(path.read_text(encoding="utf-8")))


def test_english_names_everything_other_languages_name() -> None:
    """Other languages leave out what reads as in English, never the other way round."""
    english = {
        key
        for section in GENERATED_SECTIONS
        for key in _keys(_translation("en")[section], f"{section}.")
    }
    for path in (COMPONENT / "translations").glob("*.json"):
        translation = _translation(path.stem)
        named = {
            key
            for section in GENERATED_SECTIONS
            for key in _keys(translation.get(section, {}), f"{section}.")
        }
        assert named <= english, path.stem
