use crate::{
  ExtractionConfig, FilterConfig, GroupChild, GroupedList, GroupedLists, HtmlToMarkdownOptions,
  OutputFormat, PluginConfig, html_to_markdown,
};
use std::collections::HashMap;

#[test]
fn plugins_receive_original_html_even_for_unrelated_selectors() {
  let html = "<dl><dt>A</dt><dd>B</dd></dl>";
  let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
    filter: Some(FilterConfig::exclude(&[".omit"])),
    ..Default::default()
  });
  let result = GroupedLists::definition_list().convert(html, opts.clone(), OutputFormat::Markdown);
  assert_eq!(result.markdown, html_to_markdown(html, opts));
}

#[test]
fn removing_emphasis_cannot_create_tags_or_entities() {
  for (label, expected) in [
    ("List<<strong>T</strong>>", r"- **List\<T>**: Value"),
    ("&am<b>p;</b>", r"- **\&amp;**: Value"),
    ("A&col<b>on;</b>", r"- **A\&colon;**: Value"),
  ] {
    let html = format!("<dl><dt>{label}</dt><dd>Value</dd></dl>");
    let groups = GroupedLists::definition_list();
    let result = groups.convert(&html, Default::default(), OutputFormat::Markdown);
    assert_eq!(result.markdown, expected);
    let mut stream =
      GroupedLists::definition_list().stream(Default::default(), OutputFormat::Markdown);
    let mut text = String::new();
    for byte in html.as_bytes().chunks(1) {
      text += &stream.process_chunk(std::str::from_utf8(byte).unwrap());
    }
    text += &stream.finish();
    assert_eq!(text, expected);
  }
}

#[test]
fn ignores_script_punctuation() {
  let html = "<dl><dt>A<script>:</script></dt><dd>B</dd></dl>";
  let result =
    GroupedLists::definition_list().convert(html, Default::default(), OutputFormat::Markdown);
  assert_eq!(result.markdown, "- **A**: B");
}

#[test]
fn mapped_tag_names_do_not_imply_end_tags() {
  let html = r#"<section><span class="private">Name<div>Secret</div></section>"#;
  let child = |tag: &str| GroupChild {
    target: tag.into(),
    join_single: None,
  };
  let mut groups = GroupedLists::default();
  groups.insert(
    "section".into(),
    GroupedList {
      ordered: false,
      group_by: "span".into(),
      tag_overrides: HashMap::from([("span".into(), child("strong")), ("div".into(), child("p"))]),
    },
  );
  let output = groups.convert(html, Default::default(), OutputFormat::Markdown);
  assert_eq!(output.markdown, html_to_markdown(html, Default::default()));
}

#[test]
fn inline_groups_cannot_close_excluded_paragraphs() {
  let groups = || {
    let mut groups = GroupedLists::definition_list();
    let child = |tag: &str| GroupChild {
      target: tag.into(),
      join_single: None,
    };
    groups.insert(
      "span".into(),
      GroupedList {
        ordered: false,
        group_by: "b".into(),
        tag_overrides: HashMap::from([("b".into(), child("strong")), ("i".into(), child("li"))]),
      },
    );
    groups
  };
  let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
    filter: Some(FilterConfig::exclude(&[".private"])),
    ..Default::default()
  });
  let html = r#"<p class="private"><template><div></div></template><span><b>Name</b><i>Secret</i></span></p><span><b>Public</b><i>Visible</i></span>"#;
  let expected = html_to_markdown(html, opts.clone());
  assert!(!expected.contains("Secret"));
  assert_eq!(
    groups()
      .convert(html, opts.clone(), OutputFormat::Markdown)
      .markdown,
    expected
  );
  let mut stream = groups().stream(opts, OutputFormat::Markdown);
  let mut output = String::new();
  for i in 0..html.len() {
    output += &stream.process_chunk(&html[i..i + 1]);
  }
  output += &stream.finish();
  assert_eq!(output, expected);
}

#[test]
fn filters_ignore_generated_elements() {
  let html = "<dl><dt>A</dt><dd class='test'>value</dd><dt>B</dt><dd class='test'>text<ol><li>nested</li></ol></dd></dl>";
  for tag in ["ul", "li", "strong", "span", "div", "p"] {
    let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
      filter: Some(FilterConfig::include(&[tag])),
      ..Default::default()
    });
    let expected = html_to_markdown(html, opts.clone());
    let result =
      GroupedLists::definition_list().convert(html, opts.clone(), OutputFormat::Markdown);
    assert_eq!(result.markdown, expected, "{tag}");
    let mut stream = GroupedLists::definition_list().stream(opts, OutputFormat::Markdown);
    let mut output = stream.process_chunk(html);
    output += &stream.finish();
    assert_eq!(output, expected, "{tag}");
  }
}

#[test]
fn grouped_labels_keep_source_selection() {
  let html = "<dl><dt>Label <b>secret</b></dt><dd>body</dd></dl>";
  let filtered = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
    filter: Some(FilterConfig::exclude(&["b"])),
    ..Default::default()
  });
  let result =
    GroupedLists::definition_list().convert(html, filtered.clone(), OutputFormat::Markdown);
  assert_eq!(result.markdown, html_to_markdown(html, filtered));
  assert!(!result.markdown.contains("secret"));

  let extract = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
    extraction: Some(ExtractionConfig::new(&["b"])),
    ..Default::default()
  });
  let mut stream = GroupedLists::definition_list().stream(extract, OutputFormat::Markdown);
  stream.process_chunk(html);
  stream.finish();
  assert_eq!(stream.take_extracted().unwrap()[0].text_content, "secret");
}

#[test]
fn comments_keep_stream_parity() {
  let opts = HtmlToMarkdownOptions::default();
  for comment in ["<!-->", "<!--->", "<!-- note --!>"] {
    let html = format!("<dl><dt>A</dt><dd>B</dd>{comment}<dt>C:</dt><dd>D</dd><!-- end --></dl>");
    let expected = "- **A**: B\n- **C:** D";
    let result =
      GroupedLists::definition_list().convert(&html, opts.clone(), OutputFormat::Markdown);
    assert_eq!(result.markdown, expected);
    let mut stream = GroupedLists::definition_list().stream(opts.clone(), OutputFormat::Markdown);
    let mut output = String::new();
    for chunk in html.as_bytes().chunks(1) {
      output += &stream.process_chunk(std::str::from_utf8(chunk).unwrap());
    }
    output += &stream.finish();
    assert_eq!(output, expected);
  }
}

#[test]
fn nested_custom_list_does_not_absorb_following_text() {
  let mut groups = GroupedLists::definition_list();
  groups.insert(
    "pairs".into(),
    GroupedList {
      ordered: false,
      group_by: "key".into(),
      tag_overrides: HashMap::from([
        (
          "key".into(),
          GroupChild {
            target: "em".into(),
            join_single: None,
          },
        ),
        (
          "value".into(),
          GroupChild {
            target: "li".into(),
            join_single: Some(": ".into()),
          },
        ),
      ]),
    },
  );
  let html =
    "<dl><dt>Outer</dt><dd>Before<pairs><key>X</key><value>Y</value></pairs>After</dd></dl>";
  let output = groups.convert(html, Default::default(), OutputFormat::Markdown);
  assert_eq!(
    output.markdown,
    "- **Outer**\n\n  Before\n  - *X*: Y\n\n  After"
  );
}

#[test]
fn custom_groups_keep_paragraphs_in_order() {
  let mut groups = GroupedLists::default();
  let child = |target: &str| GroupChild {
    target: target.into(),
    join_single: None,
  };
  let rule = GroupedList {
    ordered: true,
    group_by: "h3".into(),
    tag_overrides: HashMap::from([("h3".into(), child("em")), ("p".into(), child("p"))]),
  };
  groups.insert("section".into(), rule.clone());
  let html = "<section><h3>Why?</h3><p>First.</p><p>Second.</p></section>";
  let mut isolated = GroupedLists::default();
  isolated.insert("section".into(), rule);
  let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig::isolate_main());
  let expected = html_to_markdown(html, opts.clone());
  assert!(expected.contains("Second."));
  assert_eq!(
    isolated
      .convert(html, opts, OutputFormat::Markdown)
      .markdown,
    expected
  );
  let result = groups.convert(html, Default::default(), OutputFormat::Markdown);
  assert_eq!(result.markdown, "1. *Why?*\n\n   First.\n\n   Second.");
}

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
  use crate::splitter::SplitterOptions;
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
