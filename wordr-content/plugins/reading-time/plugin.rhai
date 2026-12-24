// Plugin Name: Reading Time
// Description: Shows how long a post takes to read, at 200 words a minute.
// Version: 1.0.0
// Author: WordR

add_filter("the_content", |content| {
    let post = current_post();

    if type_of(post) != "map" || post.type != "post" {
        return content;
    }

    let words = strip_tags(content).split(" ").filter(|word| word.len() > 0).len();
    let minutes = (words + 199) / 200;

    if minutes < 1 { minutes = 1; }

    `<p class="reading-time">⏱ ${minutes} min read · ${words} words</p>` + content
});

add_action("wordr_head", || "<style>.reading-time{font-size:.85rem;opacity:.65}</style>");
