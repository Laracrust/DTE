//! The data the document view receives, read from the stored payload blocks.

use serde_json::{Value, json};

use crate::casts::PayloadBlocks;
use crate::data::{GlobalModifierData, Item};
use crate::models::SiiDte;

/// Returns every variable of `dte::pdf.document`, apart from `barcode` and `cedible`.
///
/// Absent texts are empty strings and absent lists are empty, so that the view never meets an
/// undefined variable. `dte` and `blocks` carry the stored values for applications' own views.
pub(crate) fn view_data(dte: &SiiDte, blocks: &PayloadBlocks, iva_rate: u32) -> Value {
    let issuer = blocks.header_issuer.as_ref();
    let receiver = blocks.header_receiver.as_ref();
    let id_doc = blocks.header_id_doc.as_ref();
    let transport = blocks.header_transport.as_ref();
    let payment = id_doc.and_then(|id_doc| id_doc.payment.as_ref());
    let resolution_date = issuer.map_or("", |issuer| issuer.resolution_date.as_str());
    let non_billable = blocks
        .header_totals
        .as_ref()
        .map_or(0, |totals| totals.non_billable);

    let mut totals = Vec::new();
    let mut row = |label: String, amount: i64| totals.push(json!([label, money(amount)]));

    if dte.amount_exempt > 0 {
        row("Monto Exento".to_owned(), dte.amount_exempt);
    }
    if dte.amount_net > 0 {
        row("Monto Neto".to_owned(), dte.amount_net);
    }
    if dte.amount_taxes > 0 {
        row(format!("IVA ({iva_rate}%)"), dte.amount_taxes);
    }
    for (code, amount) in dte.taxes.iter().flat_map(|taxes| taxes.0.iter()) {
        row(format!("Imp. Adicional ({code})"), amount);
    }
    if non_billable != 0 {
        row("Monto No Facturable".to_owned(), non_billable);
    }

    json!({
        "dte": dte,
        "blocks": blocks,
        "type": dte.document_type,
        "folio": dte.folio.map(|folio| folio.to_string()).unwrap_or_default(),
        "issued_on": dte.issued_on.map(|date| date.strftime("%d/%m/%Y").to_string()).unwrap_or_default(),
        "issuer": {
            "rut": dte.issuer.format(),
            "name": issuer.map_or("", |issuer| &issuer.name),
            "activity": issuer.map_or("", |issuer| &issuer.activity),
            "address": issuer.map_or("", |issuer| &issuer.address),
            "commune": issuer.map_or("", |issuer| &issuer.commune),
            "city": text(issuer.and_then(|issuer| issuer.city.as_ref())),
            "telephone": text(issuer.and_then(|issuer| issuer.telephone.as_ref())),
            "email": text(issuer.and_then(|issuer| issuer.email.as_ref())),
            "branch": text(issuer.and_then(|issuer| issuer.branch.as_ref())),
        },
        "sii_office": issuer
            .and_then(|issuer| issuer.city.as_deref())
            .filter(|city| !city.is_empty())
            .unwrap_or("Santiago")
            .to_uppercase(),
        "resolution_number": issuer.map(|issuer| issuer.resolution_number.to_string()).unwrap_or_default(),
        "resolution_year": resolution_date.split('-').next().unwrap_or_default(),
        "receiver": {
            "rut": dte.receiver.format(),
            "name": receiver.map_or("", |receiver| &receiver.name),
            "activity": text(receiver.and_then(|receiver| receiver.activity.as_ref())),
            "address": text(receiver.and_then(|receiver| receiver.address.as_ref())),
            "commune": text(receiver.and_then(|receiver| receiver.commune.as_ref())),
            "city": text(receiver.and_then(|receiver| receiver.city.as_ref())),
        },
        "payment": {
            "condition": payment.map_or("", |payment| &payment.condition),
            "expiration_date": text(payment.and_then(|payment| payment.expiration_date.as_ref())),
        },
        "payments": id_doc.and_then(|id_doc| id_doc.payments.as_deref()).unwrap_or_default().iter()
            .map(|payment| json!({
                "date": payment.date,
                "amount": money(payment.amount),
                "gloss": text(payment.gloss.as_ref()),
            }))
            .collect::<Vec<_>>(),
        "transfer_motive": id_doc.and_then(|id_doc| id_doc.ind_traslado).unwrap_or(0),
        "dispatch_type": id_doc.and_then(|id_doc| id_doc.tipo_despacho).unwrap_or(0),
        "transport": transport.map(|transport| [
            ("Patente", text(transport.vehicle_plate.as_ref()).to_owned()),
            ("Patente carro", text(transport.trailer_plate.as_ref()).to_owned()),
            ("RUT transportista", transport.carrier_rut.as_ref().map(|rut| rut.format()).unwrap_or_default()),
            ("RUT chofer", transport.driver_rut.as_ref().map(|rut| rut.format()).unwrap_or_default()),
            ("Chofer", text(transport.driver_name.as_ref()).to_owned()),
            ("Destino", text(transport.destination_address.as_ref()).to_owned()),
            ("Comuna destino", text(transport.destination_commune.as_ref()).to_owned()),
            ("Ciudad destino", text(transport.destination_city.as_ref()).to_owned()),
            ("Salida", transport.departure_at.map(|at| at.strftime("%d/%m/%Y %H:%M").to_string()).unwrap_or_default()),
            ("Llegada", transport.arrival_at.map(|at| at.strftime("%d/%m/%Y %H:%M").to_string()).unwrap_or_default()),
        ].into_iter().filter(|(_, value)| !value.is_empty()).collect::<Vec<_>>()).unwrap_or_default(),
        "timber": blocks.timber_handling.as_ref().map(|timber| format!(
            "Plan CONAF {} - Rol origen {}-{}-{}",
            timber.conaf_plan_code, timber.origin_commune, timber.origin_block, timber.origin_property,
        )).unwrap_or_default(),
        "references": blocks.references.items.iter().map(|reference| json!({
            "document_type": reference.document_type,
            "folio": text(reference.folio.as_ref()),
            "date": reference.date.map(|date| date.to_string()).unwrap_or_default(),
            "reason": text(reference.reason.as_ref()),
        })).collect::<Vec<_>>(),
        "items": blocks.detail_items.items.iter().map(line).collect::<Vec<_>>(),
        "subtotals": blocks.subtotals.items.iter().map(|subtotal| json!({
            "description": subtotal.description,
            "total": subtotal.total.map(|total| money(total.round() as i64)).unwrap_or_default(),
        })).collect::<Vec<_>>(),
        "commissions": blocks.commissions.items.iter().map(|commission| json!({
            "kind": commission.kind,
            "description": commission.description,
            "rate": commission.rate.map(|rate| format!("{rate}%")).unwrap_or_default(),
            "net": commission.net.map(money).unwrap_or_default(),
            "exempt": commission.exempt.map(money).unwrap_or_default(),
            "tax": commission.tax.map(money).unwrap_or_default(),
        })).collect::<Vec<_>>(),
        "modifiers": blocks.global_modifiers.items.iter().map(modifier).collect::<Vec<_>>(),
        "other_currency": blocks.header_other_currency.as_ref()
            .map(|other| format!("{} {}", other.currency, other.total))
            .unwrap_or_default(),
        "totals": totals,
        "total": money(dte.amount_total),
    })
}

/// One detail line; its value is the `MontoItem` of the XML.
fn line(item: &Item) -> Value {
    let discount = match item.discount_amount {
        Some(amount) if amount > 0.0 => money(amount.round() as i64),
        _ if item.discount_percentage > 0.0 => format!("{}%", item.discount_percentage),
        _ => String::new(),
    };

    json!({
        "code": text(item.code.as_ref()),
        "name": item.name,
        "description": text(item.description.as_ref()),
        "quantity": item.quantity.to_string(),
        "unit": text(item.unit.as_ref()),
        "unit_price": money(item.unit_price.round() as i64),
        "discount": discount,
        "amount": money(item.calculate_amount()),
        "exempt": item.exempt,
    })
}

/// A global discount or surcharge as the label and value printed above the totals.
fn modifier(modifier: &GlobalModifierData) -> Value {
    let value = if modifier.value_type == "%" {
        format!("{}%", modifier.value)
    } else {
        money(modifier.value.round() as i64)
    };

    json!({
        "discount": modifier.kind == "D",
        "description": text(modifier.description.as_ref()),
        "value": value,
    })
}

/// Returns the text, or nothing when absent.
fn text(value: Option<&String>) -> &str {
    value.map_or("", String::as_str)
}

/// Formats whole pesos as `$1.234`.
fn money(amount: i64) -> String {
    let digits = amount.unsigned_abs().to_string();
    let mut grouped = String::new();

    // A dot goes before every group of three digits, counted from the right.
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }

    format!("{}${grouped}", if amount < 0 { "-" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::money;

    #[test]
    fn money_groups_thousands() {
        assert_eq!(money(0), "$0");
        assert_eq!(money(999), "$999");
        assert_eq!(money(1_234_567), "$1.234.567");
        assert_eq!(money(-1_000), "-$1.000");
    }
}
