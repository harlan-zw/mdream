#![cfg(feature = "markdown")]
use mdream::{GroupedLists, OutputFormat, html_to_markdown};

#[test]
fn grouping_uses_the_ordinary_converter_and_stream() {
  for (html, expected) in [
    ("<dl><dt>Term</dt><dd>Value</dd></dl>", "- **Term**: Value"),
    (
      "<dl><dt>Parameters:</dt><dd>A</dd><dd>B</dd></dl>",
      "- **Parameters:**\n  - A\n  - B",
    ),
    (
      "<dl><dt>List<<strong>T</strong>></dt><dd>Value</dd></dl>",
      r"- **List\<T>**: Value",
    ),
    (
      "<dl><dt>See <b>also:</b></dt><dd>Value</dd></dl>",
      "- **See also:** Value",
    ),
    ("<dl><dt>Term</dt><dd>A</dd><dt>bad</dt></dl>", ""),
  ] {
    let normal = html_to_markdown(html, Default::default());
    let expected = if expected.is_empty() {
      &normal
    } else {
      expected
    };
    assert_eq!(
      GroupedLists::definition_list()
        .convert(html, Default::default(), OutputFormat::Markdown)
        .markdown,
      expected
    );
    for i in 0..=html.len() {
      let mut stream =
        GroupedLists::definition_list().stream(Default::default(), OutputFormat::Markdown);
      let mut out = stream.process_chunk(&html[..i]);
      out += &stream.process_chunk(&html[i..]);
      out += &stream.finish();
      assert_eq!(out, expected, "split at {i}");
    }
  }
}

#[test]
fn keeps_oversize_items_whole() {
  use mdream::splitter::SplitterOptions;
  let chunks = GroupedLists::definition_list().split(
    "<dl><dt>Parameters:</dt><dd>A</dd><dd>B</dd><dt>X</dt><dd>Y</dd></dl>",
    Default::default(),
    &SplitterOptions {
      chunk_size: 18,
      chunk_overlap: 3,
      ..Default::default()
    },
  );
  assert_eq!(
    chunks
      .iter()
      .map(|c| c.content.as_str())
      .collect::<Vec<_>>(),
    ["- **Parameters:**\n  - A\n  - B", "- **X**: Y"]
  );
}
