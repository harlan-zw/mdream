"""Python bindings for mdream: HTML to Markdown conversion.

Re-exports the native extension surface from ``mdream._mdream``. No runtime
dependencies beyond the compiled extension.
"""

from typing import Any

from mdream._mdream import (
    MarkdownStream,
    MdreamResult,
    ExtractedElement,
    convert,
    html_to_markdown,
    html_to_text,
)

_BLOCK_TABLE_TAGS = ("table", "thead", "tbody", "tfoot", "tr")
_CELL_TAGS = ("td", "th")


def _copy_options(value: object, name: str) -> dict[str, Any]:
    if value is None:
        return {}
    if not isinstance(value, dict):
        raise TypeError(f"'{name}' must be a dict")
    return dict(value)


def flatten_tables_options(options: dict[str, Any] | None = None) -> dict[str, Any]:
    """Return ``options`` with HTML tables flattened into plain block content.

    Marketing and receipt emails are built from nested layout tables. Left as
    is, the converter renders the outer table as a Markdown table and dumps the
    inner HTML into one cell. This turns the table, its sections and its rows
    into blocks and each cell into an inline run, so a row stays on one line
    (``Total  $224.00``) while headings and lists inside cells stay intact.
    Genuine data tables lose their Markdown grid, so use this for email, not
    for general pages.

    Works with ``html_to_markdown``, ``convert`` and ``MarkdownStream``::

        mdream.html_to_markdown(html, mdream.flatten_tables_options())
    """
    merged = _copy_options(options, "options")
    plugins = _copy_options(merged.get("plugins"), "plugins")
    overrides = _copy_options(plugins.get("tag_overrides"), "plugins.tag_overrides")
    for tag in _BLOCK_TABLE_TAGS:
        overrides.setdefault(tag, {"alias": "div"})
    for tag in _CELL_TAGS:
        overrides.setdefault(tag, {"alias": "span", "exit": "  "})
    plugins["tag_overrides"] = overrides
    merged["plugins"] = plugins
    return merged


try:
    from importlib.metadata import PackageNotFoundError, version
except ImportError:  # pragma: no cover - Python < 3.8 not supported anyway
    version = None  # type: ignore[assignment]

if version is not None:
    try:
        __version__ = version("mdream-py")
    except PackageNotFoundError:  # pragma: no cover - not installed as a package
        __version__ = "0.0.0"
else:  # pragma: no cover
    __version__ = "0.0.0"

__all__ = [
    "MarkdownStream",
    "MdreamResult",
    "ExtractedElement",
    "convert",
    "html_to_markdown",
    "html_to_text",
    "flatten_tables_options",
]
