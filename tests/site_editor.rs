mod common;
use common::at;

use common::*;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

#[laravel::test]
async fn a_theme_is_built_visually(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/visual"));
    install(&app).await;
    let admin = login(&app, "admin").await;
    let send = async |path: &str, fields: &[(&str, &str)]| {
        app.post(at(&admin, path))
            .with_cookies_from(&admin)
            .form(fields.to_vec())
            .await
    };

    app.get(at(&admin, "/wordr-admin/site-editor"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("built-in theme");
    send("/wordr-admin/site-editor", &[("theme", "visual"), ("action", "create")])
        .await
        .assert_redirect();
    app.get(at(&admin, "/wordr-admin/site-editor"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("Site editor: visual");
    app.get(at(&admin, "/wordr-admin/site-editor.js"))
        .with_cookies_from(&admin)
        .await
        .assert_ok();

    let layout = json!({
        "styles": { "accent": "#ff0000", "width": "900px" },
        "templates": { "index": [
            { "type": "heading", "attrs": { "text": "Built <here> {{ csrf_token }}" } },
            { "type": "columns", "children": [{ "type": "column", "children": [
                { "type": "post-list", "children": [{ "type": "post-title" }] }
            ] }] },
        ] },
    })
    .to_string();

    let preview = send(
        "/wordr-admin/site-editor/preview",
        &[("theme", "visual"), ("template", "index"), ("layout", &layout)],
    )
    .await;
    preview.assert_ok();
    assert!(
        preview.text().contains("data-block=\"1.0.0.0\"") && preview.text().contains("Hello world"),
        "{}",
        preview.text()
    );
    assert!(
        !content("themes/visual/site-editor.json").exists(),
        "a preview writes nothing"
    );

    send("/wordr-admin/site-editor", &[("theme", "visual"), ("layout", &layout)])
        .await
        .assert_redirect();
    let front = app.get("/").await;
    front.assert_ok();
    assert!(
        front.text().contains("Built &lt;here&gt; &#123;&#123; csrf_token }}"),
        "{}",
        front.text()
    );
    assert!(front.text().contains(":root{--accent:#ff0000}.wrap{max-width:900px}"));
    assert!(!front.text().contains("data-block"));
    assert!(content("themes/visual/index.html.bak").exists());

    app.get("/wordr-admin/site-editor").await.assert_redirect();
}

#[laravel::test]
async fn rest_covers_history_fonts_and_discovery(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/history"));
    install(&app).await;
    app.command("create-theme History").await.assert_successful();
    app.command("theme-activate history").await.assert_successful();
    let admin = app::wordr::users::find_by_login("admin").await.unwrap().unwrap();
    let token = app::wordr::users::create_app_password(admin.id).await.unwrap();
    let auth = format!("Basic {}", base64(&format!("admin:{token}")));
    let send = async |path: &str, body: Value| {
        app.post(format!("/wordr-json/wordr/v2/{path}"))
            .header("authorization", &auth)
            .json(body)
            .await
    };
    let read = async |path: &str| -> Value {
        let response = app
            .get(format!("/wordr-json/wordr/v2/{path}"))
            .header("authorization", &auth)
            .await;
        response.assert_ok();
        serde_json::from_str(&response.text()).unwrap()
    };

    app.get("/wordr-json").await.assert_ok().assert_see("font-faces");

    send("templates/history//single", json!({ "content": "SECOND" }))
        .await
        .assert_ok();
    let revisions = read("templates/history//single/revisions").await;
    assert_eq!(revisions.as_array().unwrap().len(), 2, "{revisions}");
    assert_eq!(revisions[0]["content"]["raw"], "SECOND");
    send("templates/history//single/autosaves", json!({ "content": "DRAFT" }))
        .await
        .assert_ok();
    assert_eq!(
        read("templates/history//single/autosaves").await[0]["content"]["raw"],
        "DRAFT"
    );
    assert_eq!(read("templates/history//single").await["content"]["raw"], "SECOND");

    send(
        "global-styles/history",
        json!({ "styles": { "color": { "text": "#000000" } } }),
    )
    .await
    .assert_ok();
    assert_eq!(
        read("global-styles/history/revisions").await[0]["styles"]["color"]["text"],
        "#000000"
    );

    send(
        "font-families",
        json!({ "font_family_settings": "{\"fontFamily\":\"Demo\"}" }),
    )
    .await
    .assert_created();
    let family = read("font-families").await[0]["id"].as_i64().unwrap();
    let faces = format!("font-families/{family}/font-faces");
    send(&faces, json!({ "font_face_settings": "{\"fontFamily\":\"Demo\"}" }))
        .await
        .assert_created();
    assert_eq!(read(&faces).await[0]["parent"], family);

    send(
        "posts",
        json!({ "title": "Via REST", "status": "publish", "sticky": true, "content": "Body" }),
    )
    .await
    .assert_created();
    let found = read("posts?search=Via&_fields=id,sticky,title&sticky=true").await;
    assert_eq!(found[0]["title"]["rendered"], "Via REST", "{found}");
    assert!(found[0]["content"].is_null());
    let embedded = read("posts?slug=via-rest&_embed=1").await;
    assert_eq!(embedded[0]["_embedded"]["author"][0]["id"], admin.id);

    app.get("/wordr-json/wordr/v2/posts?status=draft")
        .await
        .assert_status(400);
    app.get("/wordr-json/wordr/v2/templates").await.assert_status(401);
    app.get("/wordr-json/wordr/v2/plugins").await.assert_status(401);
}

#[laravel::test]
async fn rest_follows_wordpress_rules_for_parameters_menus_and_screens(app: Application) {
    install(&app).await;
    let admin = app::wordr::users::find_by_login("admin").await.unwrap().unwrap();
    let token = app::wordr::users::create_app_password(admin.id).await.unwrap();
    let auth = format!("Basic {}", base64(&format!("admin:{token}")));
    let send = async |path: &str, body: Value| -> Value {
        let response = app
            .post(format!("/wordr-json/wordr/v2/{path}"))
            .header("authorization", &auth)
            .json(body)
            .await;
        serde_json::from_str(&response.text()).unwrap()
    };
    let read = async |path: &str| -> Value {
        let response = app
            .get(format!("/wordr-json/wordr/v2/{path}"))
            .header("authorization", &auth)
            .await;
        response.assert_ok();
        serde_json::from_str(&response.text()).unwrap()
    };

    // Child pages live under their parents, and take no comments.
    let company = send("pages", json!({ "title": "Company", "status": "publish" })).await;
    let team = send(
        "pages",
        json!({ "title": "Team", "status": "publish", "parent": company["id"] }),
    )
    .await;
    assert_eq!(team["comment_status"], "closed");
    assert!(team["link"].as_str().unwrap().ends_with("/company/team"), "{team}");
    app.get("/company/team").await.assert_ok().assert_see("Team");
    app.get("/nowhere/team").await.assert_status(404);

    for path in [
        "posts?orderby=count",
        "posts?status=hold",
        "tags?orderby=date",
        "comments?orderby=title",
        "search?type=comment",
    ] {
        app.get(format!("/wordr-json/wordr/v2/{path}"))
            .header("authorization", &auth)
            .await
            .assert_status(400);
    }
    app.get("/wordr-json/wordr/v2/posts?page=9").await.assert_status(400);

    let menu = send("menus", json!({ "name": "Top" })).await["id"].as_i64().unwrap();
    for (order, title) in [(2, "Second"), (1, "First")] {
        send(
            "menu-items",
            json!({ "title": title, "url": "https://example.com", "menus": menu, "menu_order": order }),
        )
        .await;
    }
    let items = read(&format!("menu-items?menus={menu}")).await;
    assert_eq!(items[0]["title"]["rendered"], "First", "{items}");
    assert_eq!(read(&format!("menus/{menu}")).await["count"], 2);
    // The starter header and footer menus have items of their own, but none of this menu's.
    let others = read(&format!("menu-items?menus_exclude={menu}")).await.to_string();
    assert!(!others.contains("\"First\"") && !others.contains("\"Second\""), "{others}");

    assert_eq!(read("icons/core/home").await["label"], "Home");
    assert_eq!(read("icon-collections").await[0]["slug"], "core");
    for path in ["view-config", "entity-fields", "entity-actions"] {
        assert_eq!(read(&format!("{path}?kind=postType&name=post")).await["name"], "post");
    }
    assert_eq!(
        read("users/me?context=edit").await["capabilities"]["manage_options"],
        true
    );
}
