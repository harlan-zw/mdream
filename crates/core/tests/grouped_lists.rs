use mdream::{GroupedLists, OutputFormat, html_to_markdown};

#[test]
fn every_split_keeps_complete_groups_and_late_fallback() {
  for html in [
    "<dl><dt>A</dt><dd>1</dd><dt>B:</dt><dd>x</dd><dd>y</dd></dl>",
    "<dl><dt>A</dt><dd>1</dd><dt>bad</dt></dl>",
  ] {
    let expected = if html.contains("bad") {
      html_to_markdown(html, Default::default())
    } else {
      "- **A**: 1\n- **B:**\n  - x\n  - y".into()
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
