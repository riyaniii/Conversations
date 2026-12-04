use super::*;
use crate::model::{InteractiveAction, InteractiveButton, InteractiveCard};

fn price(amount1000: Option<i64>, currency: Option<&str>) -> Option<String> {
    let amount = amount1000? as f64 / 1000.0;
    let currency = currency.filter(|code| !code.is_empty()).unwrap_or_default();
    Some(format!("{currency} {amount:.2}").trim().to_owned())
}

fn card(body: String, buttons: Vec<InteractiveButton>, thumbnail: Option<Vec<u8>>) -> Content {
    Content::Interactive {
        text: body.clone(),
        card: Some(Box::new(InteractiveCard {
            body,
            buttons,
            image: None,
            needs_phone: false,
            carousel: Vec::new(),
            thumbnail,
        })),
    }
}

fn note(message: &wa::Message) -> Option<String> {
    message
        .conversation
        .clone()
        .or_else(|| message.extended_text_message.as_option().and_then(|text| text.text.clone()))
        .filter(|text| !text.trim().is_empty())
}

pub(super) fn classify(base: &wa::Message) -> Option<Content> {
    if let Some(product) = base.product_message.as_option() {
        let snapshot = product.product.as_option();
        let mut lines = Vec::new();
        if let Some(title) = snapshot.and_then(|snapshot| snapshot.title.clone()).filter(|title| !title.is_empty()) {
            lines.push(format!("*{title}*"));
        }
        let sale = snapshot.and_then(|snapshot| price(snapshot.sale_price_amount1000, snapshot.currency_code.as_deref()));
        let regular = snapshot.and_then(|snapshot| price(snapshot.price_amount1000, snapshot.currency_code.as_deref()));
        match (sale, regular) {
            (Some(sale), Some(regular)) if sale != regular => lines.push(format!("{sale} ~{regular}~")),
            (_, Some(regular)) => lines.push(regular),
            (Some(sale), None) => lines.push(sale),
            (None, None) => {}
        }
        if let Some(description) = snapshot.and_then(|snapshot| snapshot.description.clone()).filter(|text| !text.is_empty()) {
            lines.push(description);
        }
        if let Some(body) = product.body.clone().filter(|text| !text.is_empty()) {
            lines.push(body);
        }
        if let Some(footer) = product.footer.clone().filter(|text| !text.is_empty()) {
            lines.push(format!("_{footer}_"));
        }
        if lines.is_empty() {
            lines.push("Product".to_owned());
        }
        let url = snapshot
            .and_then(|snapshot| snapshot.url.clone())
            .filter(|url| url.starts_with("https://"));
        let buttons = url
            .map(|url| {
                vec![InteractiveButton {
                    label: "View Product".to_owned(),
                    url: Some(url),
                    action: InteractiveAction::Unavailable,
                }]
            })
            .unwrap_or_default();
        let thumbnail = snapshot
            .and_then(|snapshot| snapshot.product_image.as_option())
            .and_then(|image| image.jpeg_thumbnail.clone());
        return Some(card(lines.join("\n"), buttons, thumbnail));
    }
    if let Some(order) = base.order_message.as_option() {
        let mut lines = Vec::new();
        let title = order.order_title.clone().filter(|title| !title.is_empty()).unwrap_or_else(|| "Order".to_owned());
        lines.push(format!("*{title}*"));
        let count = order.item_count.unwrap_or(0).max(0);
        let items = if count == 1 { "1 item".to_owned() } else { format!("{count} items") };
        match price(order.total_amount1000, order.total_currency_code.as_deref()) {
            Some(total) => lines.push(format!("{items} · {total}")),
            None => lines.push(items),
        }
        if let Some(message) = order.message.clone().filter(|text| !text.is_empty()) {
            lines.push(message);
        }
        return Some(card(lines.join("\n"), Vec::new(), order.thumbnail.clone()));
    }
    if let Some(request) = base.request_payment_message.as_option() {
        let amount = request
            .amount1000
            .and_then(|amount| i64::try_from(amount).ok())
            .and_then(|amount| price(Some(amount), request.currency_code_iso4217.as_deref()));
        let mut lines = vec![match amount {
            Some(amount) => format!("*Payment request* · {amount}"),
            None => "*Payment request*".to_owned(),
        }];
        if let Some(text) = request.note_message.as_option().and_then(note) {
            lines.push(text);
        }
        return Some(card(lines.join("\n"), Vec::new(), None));
    }
    if let Some(payment) = base.send_payment_message.as_option() {
        let mut lines = vec!["*Payment*".to_owned()];
        if let Some(text) = payment.note_message.as_option().and_then(note) {
            lines.push(text);
        }
        return Some(card(lines.join("\n"), Vec::new(), None));
    }
    if base.payment_invite_message.is_set() {
        return Some(card("*Payment invite*".to_owned(), Vec::new(), None));
    }
    if base.invoice_message.is_set() {
        return Some(card("*Invoice*".to_owned(), Vec::new(), None));
    }
    None
}
