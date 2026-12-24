// Plugin Name: Shortcode Kit
// Description: [button], [callout] and [faq] shortcodes for posts and pages.
// Version: 1.0.0
// Author: WordR

// [button url="/sample-page" label="Read more"]
add_shortcode("button", |attrs| {
    let url = if "url" in attrs { attrs.url } else { "#" };
    // Only web and site addresses, never script ones.
    if !(url.starts_with("/") || url.starts_with("https://") || url.starts_with("http://")) { url = "#"; }
    let label = if "label" in attrs { attrs.label } else { "Read more" };
    `<a class="sk-button" href="${esc_attr(url)}">${esc_html(label)}</a>`
});

// [callout type="tip"]Text[/callout], with type info, tip or warning.
add_shortcode("callout", |attrs, content| {
    let kind = if "type" in attrs { attrs.type } else { "info" };
    if kind != "tip" && kind != "warning" { kind = "info"; }
    `<div class="sk-callout sk-${kind}">${content}</div>`
});

// [faq q="Is it fast?"]Yes.[/faq]
add_shortcode("faq", |attrs, content| {
    let question = if "q" in attrs { attrs.q } else { "Question" };
    `<details class="sk-faq"><summary>${esc_html(question)}</summary>${content}</details>`
});

add_action("wordr_head", || `<style>
.sk-button{display:inline-block;padding:10px 20px;border-radius:8px;background:var(--accent,#4f46e5);color:#fff!important;text-decoration:none;font-weight:600}
.sk-callout{border-left:4px solid #3b82f6;background:rgba(59,130,246,.09);padding:12px 16px;border-radius:8px;margin:1em 0}
.sk-tip{border-color:#10b981;background:rgba(16,185,129,.1)}
.sk-warning{border-color:#f59e0b;background:rgba(245,158,11,.12)}
.sk-faq{border:1px solid rgba(128,128,128,.3);border-radius:8px;padding:10px 14px;margin:.6em 0}
.sk-faq summary{cursor:pointer;font-weight:600}
</style>`);
