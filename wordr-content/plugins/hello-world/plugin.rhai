// Plugin Name: Hello World
// Description: Describe what this plugin does.
// Version: 1.0.0
// Author:

// Filters receive a value and return the new one.
add_filter("the_content", |content| content + "\n<!-- hello-world -->");

// Actions return the HTML to print. Hooks: init, wordr_head, wordr_footer, sidebar, save_post, comment_post.
add_action("wordr_footer", || "");

// Use [hello-world name="World"] in any post or page.
add_shortcode("hello-world", |attrs| {
    let name = if "name" in attrs { attrs.name } else { "World" };
    `<p>Hello, ${esc_html(name)}!</p>`
});

// GET /wordr-json/hello-world/v1/hello
register_rest_route("GET", "hello-world/v1/hello", |request| #{ message: "Hello from hello-world" });
