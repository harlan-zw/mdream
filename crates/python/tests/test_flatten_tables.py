import mdream
import pytest

LAYOUT = (
    "<table role='presentation'><tr><td><h1>Title</h1>"
    "<ul><li>one</li><li>two</li></ul>"
    "<table><tr><td>inner</td></tr></table></td></tr></table>"
)


def test_default_leaks_raw_html_from_nested_layout_tables():
    assert "<table" in mdream.html_to_markdown(LAYOUT)


def test_flatten_tables_yields_clean_markdown():
    out = mdream.html_to_markdown(LAYOUT, mdream.flatten_tables_options())
    assert "<" not in out
    assert "# Title" in out
    assert "- one" in out and "- two" in out
    assert "inner" in out


def test_flatten_tables_keeps_other_options():
    opts = mdream.flatten_tables_options({"origin": "https://example.com"})
    out = mdream.html_to_markdown("<table><tr><td><a href='/x'>l</a></td></tr></table>", opts)
    assert "https://example.com/x" in out


@pytest.mark.parametrize(
    "options, field",
    [
        ([], "options"),
        ({"plugins": []}, "plugins"),
        ({"plugins": {"tag_overrides": [("td", {"alias": "span"})]}}, "plugins.tag_overrides"),
    ],
)
def test_flatten_tables_rejects_non_dicts(options, field):
    with pytest.raises(TypeError, match=rf"^'{field}' must be a dict$"):
        mdream.flatten_tables_options(options)


def test_flatten_tables_preserves_custom_cell_rendering():
    options = {"plugins": {"tag_overrides": {"td": {"alias": "strong"}}}}
    html = "<table><tr><td>total</td></tr></table>"
    assert mdream.html_to_markdown(html, mdream.flatten_tables_options(options)) == "**total**"


def test_flatten_tables_streaming_matches_one_shot():
    opts = mdream.flatten_tables_options()
    stream = mdream.MarkdownStream(opts)
    joined = "".join(stream.process_chunk(LAYOUT[i : i + 5]) for i in range(0, len(LAYOUT), 5))
    joined += stream.finish()
    assert joined == mdream.html_to_markdown(LAYOUT, opts)


def test_flatten_tables_keeps_a_row_on_one_line():
    html = "<table><tr><td>Subtotal</td><td>$16.75</td></tr><tr><td>Tax</td><td>$1.58</td></tr></table>"
    lines = [l.strip() for l in mdream.html_to_markdown(html, mdream.flatten_tables_options()).split("\n") if l.strip()]
    assert lines == ["Subtotal  $16.75", "Tax  $1.58"]
