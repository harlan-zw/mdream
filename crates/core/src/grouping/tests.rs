use crate::{
  ExtractionConfig, FilterConfig, GroupChild, GroupedList, GroupedLists, HtmlToMarkdownOptions,
  OutputFormat, PluginConfig, html_to_markdown,
};
use std::collections::HashMap;

#[test]
fn inherits_label_inclusion_and_respects_exclusions() {
  let html = r#"<dl class="keep"><dt>A<span>:</span></dt><dd>B</dd><dt>C<span class="omit">:</span></dt><dd>D</dd></dl>"#;
  let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
    filter: Some(FilterConfig {
      include: Some(vec![".keep".into()]),
      exclude: Some(vec![".omit".into()]),
      ..Default::default()
    }),
    ..Default::default()
  });
  let result = GroupedLists::definition_list().convert(html, opts, OutputFormat::Markdown);
  assert_eq!(result.markdown, "- **A:** B\n- **C**: D");
}

#[test]
fn visible_formatted_label_keeps_its_separator() {
  let html = "<dl><dt><em>A:</em></dt><dd>B</dd></dl>";
  let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
    filter: Some(FilterConfig::exclude(&[".skip"])),
    ..Default::default()
  });
  let grouped = |opts| {
    GroupedLists::definition_list()
      .convert(html, opts, OutputFormat::Markdown)
      .markdown
  };
  assert_eq!(grouped(opts), grouped(Default::default()));
}

#[test]
fn ignores_discarded_punctuation() {
  for child in [
    "<span hidden>:</span>",
    "<small class='skip'>:</small>",
    "<script>:</script>",
  ] {
    let html = format!("<dl><dt>A{child}</dt><dd>B</dd></dl>");
    let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
      filter: Some(FilterConfig::exclude(&[".skip"])),
      ..Default::default()
    });
    let result = GroupedLists::definition_list().convert(&html, opts, OutputFormat::Markdown);
    assert_eq!(result.markdown, "- **A**: B", "{child}");
  }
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
  let expected = "- **Public**\n  - Visible";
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
fn comments_and_hidden_terms_keep_stream_parity() {
  let opts = HtmlToMarkdownOptions::default().with_plugins(PluginConfig {
    filter: Some(FilterConfig::exclude(&[r#"a[title="a,dl.x"]"#])),
    ..Default::default()
  });
  for comment in ["<!-->", "<!--->", "<!-- note --!>"] {
    let html = format!(
      "<dl><dt>A<strong hidden>secret</strong></dt><dd>B</dd>{comment}<dt>C:</dt><dd>D</dd><!-- end --></dl>"
    );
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
