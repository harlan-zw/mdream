# Pytest suite for the mdream Python bindings.
#
# Build and install the extension first:
#     maturin develop
# Run:
#     pytest crates/python/tests/

import json
from importlib.metadata import version
from pathlib import Path

import pytest

import mdream


CASES = json.loads(Path(__file__).with_name("parity.json").read_text(encoding="utf-8"))
CHUNK_SIZES = [1, 3, 7, 64, 4096]


@pytest.mark.parametrize("case", CASES, ids=[case["name"] for case in CASES])
def test_one_shot_matches_shared_fixture(case):
    result = mdream.convert(case["html"], case.get("python_options"))
    assert result.markdown == case["markdown"]
    assert (result.frontmatter or None) == case.get("frontmatter")
    assert result.truncated is False


@pytest.mark.parametrize("case", CASES, ids=[case["name"] for case in CASES])
def test_html_to_markdown_matches_shared_fixture(case):
    assert mdream.html_to_markdown(case["html"], case.get("python_options")) == case["markdown"]


@pytest.mark.parametrize("case", CASES, ids=[case["name"] for case in CASES])
def test_stream_matches_shared_fixture(case):
    html = case["html"]
    for size in CHUNK_SIZES:
        stream = mdream.MarkdownStream(case.get("python_options"))
        chunks = [stream.process_chunk(html[i : i + size]) for i in range(0, len(html), size)]
        chunks.append(stream.finish())
        assert "".join(chunks) == case["markdown"], f"chunk size {size}"


def test_documented_plugin_option_shapes_work():
    # Review F1 guard: every option value shape the README documents must
    # be accepted end-to-end at the Python level without TypeError.
    html = "<main><h1>Title</h1><p>Hello <em>world</em>.</p></main>"
    shapes = [
        {"plugins": {"isolate_main": True}},
        {"plugins": {"tailwind": True}},
        {"plugins": {"frontmatter": {"additional_fields": {"k": "v"}}}},
    ]
    for options in shapes:
        md = mdream.html_to_markdown(html, options)
        assert isinstance(md, str)
        assert md


def test_html_to_text_omits_markdown_syntax():
    html = "<h1>Title</h1><p>Some <strong>bold</strong> text.</p>"
    text = mdream.html_to_text(html)
    assert text == mdream.convert(html, {"format": "text"}).markdown
    assert "Title" in text
    assert "bold" in text
    assert "#" not in text
    assert "**" not in text


def test_version_is_exposed():
    assert mdream.__version__ == version("mdream")
