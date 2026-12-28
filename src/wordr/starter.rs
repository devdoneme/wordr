//! The pages and menus a new site starts with, so it works as soon as it is installed.
//! Every bundled theme shows the header menu (`primary`) and the footer menu (`footer`).

use super::{menus, posts, terms};

/// Title, slug and body of each starter page, in menu order.
fn pages(email: &str) -> Vec<(&'static str, &'static str, String)> {
    let contact = if email.is_empty() {
        "<p>Send us a message through the contact details below.</p>".to_owned()
    } else {
        format!("<p>Email us at <a href=\"mailto:{email}\">{email}</a>. We usually reply within two business days.</p>")
    };

    vec![
        (
            "About",
            "about",
            "<p>Tell your visitors who you are, what you do and why it matters to them.</p>\
             <p>Replace this text from the editor, then add your story, your team or your mission.</p>"
                .to_owned(),
        ),
        (
            "Contact",
            "contact",
            format!(
                "<p>Questions, feedback or partnership ideas? We would love to hear from you.</p>{contact}"
            ),
        ),
        (
            "FAQ",
            "faq",
            "<h2>How do I get started?</h2>\
             <p>Describe the first step a visitor should take.</p>\
             <h2>Where can I find more help?</h2>\
             <p>Point visitors to your documentation, your contact page or your support channel.</p>"
                .to_owned(),
        ),
        (
            "Privacy Policy",
            "privacy-policy",
            "<h2>What information we collect</h2>\
             <p>Describe the personal information you collect, such as name, email address and comments.</p>\
             <h2>How we use it</h2>\
             <p>Explain why you collect it and how long you keep it.</p>\
             <h2>Your rights</h2>\
             <p>Explain how visitors can ask to see, change or delete their information.</p>"
                .to_owned(),
        ),
        (
            "Terms of Service",
            "terms-of-service",
            "<h2>Using this site</h2>\
             <p>Describe the rules visitors agree to when they use this site.</p>\
             <h2>Changes to these terms</h2>\
             <p>Explain how and when you will tell visitors about changes.</p>"
                .to_owned(),
        ),
    ]
}

/// Creates the starter pages as drafts, a header menu with all of them and a footer menu with the legal pages.
/// Menus show a page only once it is published. A menu location that is already set is left alone.
pub async fn create(author_id: i64, email: &str) -> laravel::Result<()> {
    let mut created = Vec::new();

    for (title, slug, content) in pages(email) {
        let id = posts::insert(&posts::Draft {
            author_id,
            post_type: "page",
            title,
            content: &content,
            excerpt: "",
            slug,
            // Drafts until the owner has reviewed them and publishes them.
            status: "draft",
            comment_status: "closed",
            date: None,
        })
        .await?;
        created.push((id, title));
    }

    if menus::assigned("primary").await? == 0 {
        let menu = terms::ensure("nav_menu", "Main menu").await?;

        for (order, (id, title)) in created.iter().enumerate() {
            menus::add_item(menu, title, menus::Target::Post(*id), 0, order as i64, author_id).await?;
        }

        menus::assign("primary", menu).await?;
    }

    if menus::assigned("footer").await? == 0 {
        let menu = terms::ensure("nav_menu", "Footer menu").await?;

        for (order, (id, title)) in created.iter().enumerate() {
            if matches!(*title, "Privacy Policy" | "Terms of Service" | "Contact") {
                menus::add_item(menu, title, menus::Target::Post(*id), 0, order as i64, author_id).await?;
            }
        }

        menus::assign("footer", menu).await?;
    }

    Ok(())
}
