import mdream

import pytest


@pytest.mark.parametrize(
    "html",
    [
        '<a href="u"></a>',
        '<a href="u"> </a>',
        '<a href="u"><span></span></a>',
        '<a href="u"><b></b></a>',
    ],
)
def test_empty_link_cleanup_drops_links_without_visible_content(html):
    options = {"clean": {"empty_link_text": True}}
    assert "[](u)" not in mdream.convert(f"<p>a {html} b</p>", options).markdown


def test_links_with_content_are_kept():
    options = {"clean": {"empty_link_text": True}}
    assert mdream.convert('<a href="u">x</a>', options).markdown == "[x](u)"
    assert mdream.convert('<a href="u"><img src="i.png" alt="x"></a>', options).markdown == "[![x](i.png)](u)"


def test_empty_link_cleanup_can_be_disabled_explicitly():
    opts = {"clean": {"empty_link_text": False}}
    assert "[](u)" in mdream.convert('<a href="u"></a>', opts).markdown
    assert "[](u)" in mdream.convert('<a href="u"></a>', {"clean": None}).markdown
