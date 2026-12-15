#![cfg(feature = "grouped")]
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

#[test]
fn split_keeps_rows_after_trimming_and_fragment_cleanup() {
  use mdream::{CleanConfig, HtmlToMarkdownOptions, splitter::SplitterOptions};
  for prefix in [
    "<br>".repeat(25),
    r##"<a href="#unknown-fragment-with-a-long-name">Intro</a>"##.to_string(),
  ] {
    let html =
      format!("{prefix}<dl><dt>Parameters:</dt><dd>foo</dd><dd>bar</dd><dt>X</dt><dd>Y</dd></dl>");
    let chunks = GroupedLists::definition_list().split(
      &html,
      HtmlToMarkdownOptions {
        clean: Some(CleanConfig {
          fragments: true,
          ..Default::default()
        }),
        ..Default::default()
      },
      &SplitterOptions {
        chunk_size: 10,
        chunk_overlap: 3,
        ..Default::default()
      },
    );
    let content: Vec<_> = chunks.iter().map(|c| c.content.as_str()).collect();
    assert!(
      content.contains(&"- **Parameters:**\n  - foo\n  - bar"),
      "{content:?}"
    );
    assert!(content.contains(&"- **X**: Y"), "{content:?}");
  }
}
