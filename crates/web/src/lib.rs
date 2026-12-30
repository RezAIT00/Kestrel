//! Offline HTML packaging for Kestrel browser builds.
#![forbid(unsafe_code)]
use base64::{Engine, engine::general_purpose::STANDARD};

/// Optional trusted local editor assets. Project JSON is always encoded as data.
pub struct Editor<'a> {
    pub markup: &'a str,
    pub css: &'a str,
    pub js: &'a str,
}

/// Build the offline editor. Scripts share a private scope in the bundled file.
pub fn studio(wasm: &[u8], project: Option<&str>) -> Result<String, &'static str> {
    const SCRIPT: &str = concat!(
        "(() => {\n\"use strict\";\n",
        include_str!("../../../web/studio/shared.js"),
        "\n",
        include_str!("../../../web/studio/tree.js"),
        "\n",
        include_str!("../../../web/studio/inspector.js"),
        "\n",
        include_str!("../../../web/studio/materials.js"),
        "\n",
        include_str!("../../../web/studio/assets.js"),
        "\n",
        include_str!("../../../web/studio/tiles.js"),
        "\n",
        include_str!("../../../web/studio/terrain.js"),
        "\n",
        include_str!("../../../web/studio/prefabs.js"),
        "\n",
        include_str!("../../../web/studio/timeline.js"),
        "\n",
        include_str!("../../../web/studio/lab.js"),
        "\n",
        include_str!("../../../web/studio/review.js"),
        "\n",
        include_str!("../../../web/studio/code.js"),
        "\n",
        include_str!("../../../web/studio/rust.js"),
        "\n",
        include_str!("../../../web/studio/sensors.js"),
        "\n",
        include_str!("../../../web/studio/policy.js"),
        "\n",
        include_str!("../../../web/studio/design.js"),
        "\n",
        include_str!("../../../web/studio/files.js"),
        "\n",
        include_str!("../../../web/studio/levels.js"),
        "\n",
        include_str!("../../../web/studio/main.js"),
        "\n})();",
    );
    bundle(
        "Kestrel Studio",
        wasm,
        project,
        Some(Editor {
            markup: include_str!("../../../web/studio.html"),
            css: include_str!("../../../web/studio.css"),
            js: SCRIPT,
        }),
    )
}

pub fn bundle(
    title: &str,
    wasm: &[u8],
    project: Option<&str>,
    editor: Option<Editor<'_>>,
) -> Result<String, &'static str> {
    if !wasm.starts_with(b"\0asm\x01\0\0\0") {
        return Err("input is not a WebAssembly 1.0 module");
    }
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mode = if editor.is_some() { " data-studio" } else { "" };
    let Editor { markup, css, js } = editor.unwrap_or(Editor {
        markup: r#"<canvas id="glcanvas" tabindex="0" aria-label="Game"></canvas>"#,
        css: "",
        js: "",
    });
    let stylesheet = include_str!("../../../web/base.css");
    let bridge = include_str!("../../../web/vendor/gl.js");
    let license = include_str!("../../../web/vendor/LICENSE-miniquad");
    let notices = include_str!("../../../web/vendor/THIRD-PARTY.txt").replace("</", "<\\/");
    let pads = include_str!("../../input/gamepads.js");
    let sound = include_str!("../../audio/js/kestrel_audio.js");
    let sockets = include_str!("../../sockets/web.js");
    let boot = include_str!("../../../web/boot.js");
    let data = STANDARD.encode(wasm);
    let project = STANDARD.encode(project.unwrap_or(""));
    Ok(format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>{title}</title>
<style id="base">{stylesheet}</style>
<style>{css}</style>
</head><body{mode}>
{markup}
<div id="loading" role="status">Starting Kestrel…</div>
<script type="application/octet-stream" id="binary">{data}</script>
<script type="application/octet-stream" id="project">{project}</script>
<script type="text/plain" id="third-party">{notices}</script>
<script id="platform">/* miniquad 0.4.11
{license}
*/
{bridge}
{pads}
{sound}
{sockets}
</script>
<script id="bootstrap">{boot}</script>
<script>{js}</script>
</body></html>
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_text_and_embedded_data() {
        let html = bundle(
            "</title>&hi",
            b"\0asm\x01\0\0\0",
            Some("</script><script>hack()"),
            None,
        )
        .unwrap();
        assert!(html.contains("&lt;/title&gt;&amp;hi"));
        assert!(!html.contains("hack()"));
        assert_eq!(html.matches("</script>").count(), 6);
        assert!(html.contains("KESTREL — THIRD-PARTY NOTICES"));
        assert!(!html.contains("data-studio=\"true\""));
        assert!(bundle("Demo", b"bad", None, None).is_err());
    }
}
