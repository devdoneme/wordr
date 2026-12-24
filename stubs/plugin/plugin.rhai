// Plugin Name: __NAME__
// Description: Describe what this plugin does.
// Version: 1.0.0
// Author:

// Filters receive a value and return the new one.
add_filter("the_content", |content| content + "\n<!-- __SLUG__ -->");

// Actions return the HTML to print. Hooks: init, wordr_head, wordr_footer, sidebar, save_post, comment_post.
add_action("wordr_footer", || "");

// Use [__SLUG__ name="World"] in any post or page.
add_shortcode("__SLUG__", |attrs| {
    let name = if "name" in attrs { attrs.name } else { "World" };
    `<p>Hello, ${esc_html(name)}!</p>`
});

// GET /wordr-json/__SLUG__/v1/hello
register_rest_route("GET", "__SLUG__/v1/hello", |request| #{ message: "Hello from __SLUG__" });
