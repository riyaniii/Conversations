use gtk::prelude::*;
use gtk::{gio, glib};

use crate::application::ConversationsApplication;
use crate::integrations::{ChatObject, summary};

const INTERFACE: &str = r#"
<node>
  <interface name="org.gnome.Shell.SearchProvider2">
    <method name="GetInitialResultSet">
      <arg type="as" name="terms" direction="in"/>
      <arg type="as" name="results" direction="out"/>
    </method>
    <method name="GetSubsearchResultSet">
      <arg type="as" name="previous_results" direction="in"/>
      <arg type="as" name="terms" direction="in"/>
      <arg type="as" name="results" direction="out"/>
    </method>
    <method name="GetResultMetas">
      <arg type="as" name="identifiers" direction="in"/>
      <arg type="aa{sv}" name="metas" direction="out"/>
    </method>
    <method name="ActivateResult">
      <arg type="s" name="identifier" direction="in"/>
      <arg type="as" name="terms" direction="in"/>
      <arg type="u" name="timestamp" direction="in"/>
    </method>
    <method name="LaunchSearch">
      <arg type="as" name="terms" direction="in"/>
      <arg type="u" name="timestamp" direction="in"/>
    </method>
  </interface>
</node>
"#;

const LIMIT: usize = 12;

pub fn register(connection: &gio::DBusConnection, object_path: &str) -> Result<gio::RegistrationId, glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(INTERFACE)?;
    let interface = node
        .lookup_interface("org.gnome.Shell.SearchProvider2")
        .expect("the search provider interface is defined");
    connection
        .register_object(&format!("{object_path}/SearchProvider"), &interface)
        .method_call(|_, _, _, _, method, parameters, invocation| {
            let reply = match method {
                "GetInitialResultSet" => parameters.get::<(Vec<String>,)>().map(|(terms,)| (search(&terms),).to_variant()),
                "GetSubsearchResultSet" => parameters
                    .get::<(Vec<String>, Vec<String>)>()
                    .map(|(_, terms)| (search(&terms),).to_variant()),
                "GetResultMetas" => parameters.get::<(Vec<String>,)>().map(|(ids,)| metas(&ids)),
                "ActivateResult" => parameters.get::<(String, Vec<String>, u32)>().map(|(id, _, _)| {
                    let app = ConversationsApplication::instance();
                    if app.whatsapp().chat(&id).is_some() {
                        app.open_window().show_chat(&id);
                    }
                    ().to_variant()
                }),
                "LaunchSearch" => parameters.get::<(Vec<String>, u32)>().map(|(terms, _)| {
                    ConversationsApplication::instance().open_window().search_chats(&terms.join(" "));
                    ().to_variant()
                }),
                _ => None,
            };
            match reply {
                Some(value) => invocation.return_value(Some(&value)),
                None => invocation.return_error(gio::DBusError::InvalidArgs, "unexpected call"),
            }
        })
        .build()
}

fn hidden() -> bool {
    let app = ConversationsApplication::instance();
    if app.settings().string("app-lock").is_empty() {
        return false;
    }
    app.window().is_none_or(|window| window.is_locked())
}

fn search(terms: &[String]) -> Vec<String> {
    if hidden() {
        return Vec::new();
    }
    let terms: Vec<String> = terms.iter().map(|term| summary::fold(term)).filter(|term| !term.is_empty()).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let client = ConversationsApplication::instance().whatsapp();
    let mut found: Vec<(i64, String)> = client
        .chats()
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|object| object.downcast::<ChatObject>().ok())
        .filter(|chat| {
            let data = chat.chat();
            !data.locked && !(data.name.trim().is_empty() && data.last.is_none() && chat.is_group())
        })
        .filter(|chat| {
            let name = summary::fold(&chat.name());
            let id = chat.id();
            let number = whatsapp::model::phone_of(&id).unwrap_or_default();
            terms.iter().all(|term| name.contains(term.as_str()) || (!number.is_empty() && number.contains(term.as_str())))
        })
        .map(|chat| (chat.chat().last_activity, chat.id()))
        .collect();
    found.sort_by(|first, second| second.0.cmp(&first.0));
    found.into_iter().take(LIMIT).map(|(_, id)| id).collect()
}

fn metas(ids: &[String]) -> glib::Variant {
    let app = ConversationsApplication::instance();
    let client = app.whatsapp();
    let previews = app.settings().boolean("notification-previews") && !hidden();
    let metas = ids.iter().filter_map(|id| client.chat(id)).map(|chat| {
        let dict = glib::VariantDict::new(None);
        dict.insert("id", chat.id());
        dict.insert("name", chat.name());
        let description = if previews {
            summary::chat_preview(&chat.chat(), None, "")
        } else {
            String::new()
        };
        if !description.is_empty() {
            dict.insert("description", description);
        }
        let icon: gio::Icon = match chat.avatar() {
            Some(path) => gio::FileIcon::new(&gio::File::for_path(path)).upcast(),
            None if chat.is_group() => gio::ThemedIcon::new("system-users-symbolic").upcast(),
            None => gio::ThemedIcon::new("avatar-default-symbolic").upcast(),
        };
        if let Some(icon) = icon.serialize() {
            dict.insert_value("icon", &icon);
        }
        dict.end()
    });
    glib::Variant::tuple_from_iter([glib::Variant::array_from_iter_with_type(glib::VariantTy::VARDICT, metas)])
}
