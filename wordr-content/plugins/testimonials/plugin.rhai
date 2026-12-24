// Plugin Name: Testimonials
// Description: A Testimonials post type, a [testimonial] shortcode, a widget and a REST route.
// Version: 1.0.0
// Author: WordR

register_post_type("testimonial", #{ label: "Testimonials", has_archive: true, show_in_rest: true });

fn card(quote, author) {
    `<blockquote class="tm-card"><p>“${quote}”</p><cite>${esc_html(author)}</cite></blockquote>`
}

// [testimonial author="Lan, CTO"]We shipped in a week.[/testimonial]
add_shortcode("testimonial", |attrs, content| {
    let author = if "author" in attrs { attrs.author } else { "A happy customer" };
    card(content, author)
});

// The widget's content is the quote.
register_widget("testimonial", "Testimonial", |content| card(esc_html(content), "A customer"));

// GET /wordr-json/testimonials/v1/random
register_rest_route("GET", "testimonials/v1/random", |request| #{ quote: "We shipped in a week.", author: "Lan, CTO" });

add_action("wordr_head", || `<style>
.tm-card{margin:1.2em 0;padding:18px 22px;border-radius:14px;border:1px solid rgba(128,128,128,.25)}
.tm-card p{margin:0 0 8px;font-size:1.08em}
.tm-card cite{opacity:.65;font-style:normal;font-size:.9em}
</style>`);
