//! Constraint tables shared by the data types and the payload blocks, and the checker that reads them.
//!
//! The tables are the PHP `DteRules` constants, verbatim.

use std::fmt::Display;

use laracrust_rut::Rut;
use laravel::time::civil::{Date, DateTime};
use laravel::validation::InvalidInput;
use serde_json::{Map, Value};

/// Pairs of a dot-separated field path (`*` walks every element) and its pipe-separated rules.
pub type Rules = &'static [(&'static str, &'static str)];

/// PHP `DteRules::COMMISSIONS`.
pub const COMMISSIONS: Rules = &[
    ("items", r"present|array|max:20"),
    ("items.*.description", r"required|string|max:60|min:1"),
    ("items.*.exempt", r"nullable|integer|min:0|max_digits:18"),
    ("items.*.net", r"nullable|integer|min:0|max_digits:18"),
    (
        "items.*.rate",
        r"nullable|numeric|min:0.01|max:999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    ("items.*.tax", r"nullable|integer|min:0|max_digits:18"),
    ("items.*.type", r"required|string|min:1|in:C,O"),
];

/// PHP `DteRules::DETAIL_ITEMS`.
pub const DETAIL_ITEMS: Rules = &[
    ("items", r"present|array|max:60"),
    ("items.*.code", r"nullable|string|max:35"),
    ("items.*.code_type", r"nullable|string|max:10"),
    ("items.*.description", r"nullable|string|max:1000"),
    ("items.*.discount_amount", r"nullable|numeric|min:0"),
    (
        "items.*.discount_percentage",
        r"nullable|numeric|min:0|max:999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    ("items.*.exempt", r"required|boolean"),
    ("items.*.name", r"required|string|max:80"),
    (
        "items.*.quantity",
        r"nullable|numeric|min:0|max:999999999999.999999|regex:/^\d+(\.\d{1,6})?$/",
    ),
    ("items.*.taxes", r"nullable|array|max:2"),
    ("items.*.taxes.*", r"required|integer|min:0|max_digits:18"),
    ("items.*.unit", r"nullable|string|max:4"),
    (
        "items.*.unit_price",
        r"nullable|numeric|min:0|max:999999999999.999999|regex:/^\d+(\.\d{1,6})?$/",
    ),
];

/// PHP `DteRules::DOCUMENT`.
pub const DOCUMENT: Rules = &[
    (
        "document_type",
        r"required|integer|in:30,32,33,34,39,41,43,46,52,56,61",
    ),
    ("folio", r"required|integer|min:1|max_digits:10"),
    ("ind_mnt_neto", r"nullable|integer|in:0,1,2"),
    (
        "ind_traslado",
        r"nullable|integer|in:1,2,3,4,5,6,7,8,9|min:1",
    ),
    (
        "issued_on",
        r"required|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
    ("non_rebillable", r"nullable|integer|in:1|min:1"),
    ("tipo_despacho", r"nullable|integer|in:1,2,3|min:1"),
];

/// PHP `DteRules::EMISSION_GEOREF`.
pub const EMISSION_GEOREF: Rules = &[
    ("latitude", r"required|string|max:30"),
    ("longitude", r"required|string|max:30"),
    ("reference_system", r"required|integer|max:9|min:1"),
];

/// PHP `DteRules::GLOBAL_MODIFIER`.
pub const GLOBAL_MODIFIER: Rules = &[
    ("description", r"nullable|string|max:45"),
    ("target", r"nullable|integer|in:0,1,2"),
    ("type", r"required|string|max:1|min:1|in:D,R"),
    (
        "value",
        r"required|numeric|min:0.01|max:9999999999999999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    ("value_type", r"required|string|max:1|min:1|in:%,$"),
];

/// PHP `DteRules::GLOBAL_MODIFIERS`.
pub const GLOBAL_MODIFIERS: Rules = &[
    ("items", r"present|array|max:20"),
    ("items.*.description", r"nullable|string|max:45"),
    ("items.*.target", r"nullable|integer|in:0,1,2"),
    ("items.*.type", r"required|string|max:1|min:1|in:D,R"),
    (
        "items.*.value",
        r"required|numeric|min:0.01|max:9999999999999999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    ("items.*.value_type", r"required|string|max:1|min:1|in:%,$"),
];

/// PHP `DteRules::HEADER_ID_DOC`.
pub const HEADER_ID_DOC: Rules = &[
    (
        "document_type",
        r"required|integer|in:30,32,33,34,39,41,43,46,52,56,61",
    ),
    (
        "exempt_amount_override",
        r"nullable|integer|min:0|max_digits:18",
    ),
    ("ind_mnt_neto", r"nullable|integer|in:0,1,2"),
    (
        "ind_traslado",
        r"nullable|integer|in:1,2,3,4,5,6,7,8,9|min:1",
    ),
    (
        "issued_on",
        r"required|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
    ("non_rebillable", r"nullable|integer|in:1|min:1"),
    ("payment.condition", r"nullable|integer|in:1,2,3|min:1"),
    (
        "payment.expiration_date",
        r"nullable|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
    ("payments", r"nullable|array|max:30"),
    ("payments.*.amount", r"required|integer|min:0|max_digits:18"),
    (
        "payments.*.date",
        r"required|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
    ("payments.*.gloss", r"nullable|string|max:40"),
    ("tax_exempt", r"nullable|boolean"),
    ("tipo_despacho", r"nullable|integer|in:1,2,3|min:1"),
];

/// PHP `DteRules::HEADER_OTHER_CURRENCY`.
pub const HEADER_OTHER_CURRENCY: Rules = &[
    (
        "commercial_margin",
        r"nullable|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "currency",
        r"required|string|max:15|in:BOLIVAR,BOLIVIANO,CHELIN,CORONA DIN,CORONA NOR,CORONA SC,CRUZEIRO REAL,DIRHAM,DOLAR AUST,DOLAR CAN,DOLAR HK,DOLAR NZ,DOLAR SIN,DOLAR TAI,DOLAR USA,DRACMA,ESCUDO,EURO,FLORIN,FRANCO BEL,FRANCO FR,FRANCO SZ,GUARANI,LIBRA EST,LIRA,MARCO AL,MARCO FIN,NUEVO SOL,OTRAS MONEDAS,PESETA,PESO,PESO CL,PESO COL,PESO MEX,PESO URUG,RAND,RENMINBI,RUPIA,SUCRE,YEN",
    ),
    (
        "exchange_rate",
        r"nullable|numeric|min:0.0001|max:999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "exempt",
        r"nullable|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "livestock_base",
        r"nullable|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "net",
        r"nullable|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "tax",
        r"nullable|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "total",
        r"required|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "unretained_tax",
        r"nullable|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    ("withheld_taxes", r"nullable|array|max:20"),
    (
        "withheld_taxes.*.amount",
        r"required|numeric|min:0.0001|max:99999999999999.9999|regex:/^\d+(\.\d{1,4})?$/",
    ),
    (
        "withheld_taxes.*.rate",
        r"nullable|numeric|min:0.01|max:999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    (
        "withheld_taxes.*.type",
        r"required|integer|max:3|in:14,15,16,17,18,19,23,24,25,26,27,28,30,31,32,33,34,35,36,37,38,39,40,41,44,45,46,47,48,49,50,51,52,53,54,55,271,301,321,331,341,361,371,481",
    ),
];

/// PHP `DteRules::ISSUER`.
pub const ISSUER: Rules = &[
    ("activity", r"required|string|max:80|min:1"),
    ("activity_code", r"required|array|max:4"),
    ("activity_code.*", r"integer|min:1|max_digits:6"),
    ("address", r"required|string|max:70"),
    ("branch", r"nullable|string|max:20"),
    ("city", r"nullable|string|max:20"),
    ("commune", r"required|string|max:20"),
    ("email", r"nullable|email|max:80"),
    ("name", r"required|string|max:100"),
    (
        "resolution_date",
        r"required|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
    ("resolution_number", r"required|integer|min:0|max_digits:6"),
    ("rut", r"required|sii_rut"),
    ("telephone", r"nullable|string|max:20"),
];

/// PHP `DteRules::ITEM`.
pub const ITEM: Rules = &[
    ("code", r"nullable|string|max:35"),
    ("code_type", r"nullable|string|max:10"),
    ("description", r"nullable|string|max:1000"),
    ("discount_amount", r"nullable|numeric|min:0"),
    (
        "discount_percentage",
        r"nullable|numeric|min:0|max:999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    ("exempt", r"required|boolean"),
    ("name", r"required|string|max:80"),
    (
        "quantity",
        r"nullable|numeric|min:0|max:999999999999.999999|regex:/^\d+(\.\d{1,6})?$/",
    ),
    ("taxes", r"nullable|array|max:2"),
    ("taxes.*", r"required|integer|min:0|max_digits:18"),
    ("unit", r"nullable|string|max:4"),
    (
        "unit_price",
        r"nullable|numeric|min:0|max:999999999999.999999|regex:/^\d+(\.\d{1,6})?$/",
    ),
];

/// PHP `DteRules::PAYMENT_TERM`.
pub const PAYMENT_TERM: Rules = &[
    ("condition", r"required|integer|in:1,2,3"),
    (
        "expiration_date",
        r"nullable|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
];

/// PHP `DteRules::RECEIVER`.
pub const RECEIVER: Rules = &[
    ("activity", r"nullable|string|max:40"),
    ("address", r"nullable|string|max:70"),
    ("city", r"nullable|string|max:20"),
    ("commune", r"nullable|string|max:20"),
    ("email", r"nullable|email|max:80"),
    ("name", r"required|string|max:100"),
    ("rut", r"required|sii_rut"),
];

/// PHP `DteRules::REFERENCE`.
pub const REFERENCE: Rules = &[
    (
        "date",
        r"nullable|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
    ("document_type", r"required"),
    ("folio", r"required|string|max:18|min:1"),
    ("reason", r"nullable|string|max:90"),
    ("reference_code", r"nullable|integer|in:1,2,3|min:1"),
];

/// PHP `DteRules::REFERENCES`.
pub const REFERENCES: Rules = &[
    ("items", r"present|array|max:40"),
    (
        "items.*.date",
        r"nullable|date|date_format:Y-m-d|after_or_equal:2000-01-01|before_or_equal:2050-12-31",
    ),
    ("items.*.document_type", r"required"),
    ("items.*.folio", r"required|string|max:18|min:1"),
    ("items.*.reason", r"nullable|string|max:90"),
    ("items.*.reference_code", r"nullable|integer|in:1,2,3|min:1"),
];

/// PHP `DteRules::SUBTOTALS`.
pub const SUBTOTALS: Rules = &[
    ("items", r"present|array|max:20"),
    (
        "items.*.additional_tax",
        r"nullable|numeric|min:0.01|max:9999999999999999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    ("items.*.description", r"required|string|max:40"),
    ("items.*.detail_lines", r"nullable|array|max:60"),
    ("items.*.detail_lines.*", r"integer|min:1"),
    (
        "items.*.exempt",
        r"nullable|numeric|min:0.01|max:9999999999999999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    (
        "items.*.net",
        r"nullable|numeric|min:0.01|max:9999999999999999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    ("items.*.order", r"nullable|integer|max:99|min:1"),
    (
        "items.*.tax",
        r"nullable|numeric|min:0.01|max:9999999999999999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
    (
        "items.*.total",
        r"nullable|numeric|min:0.01|max:9999999999999999.99|regex:/^\d+(\.\d{1,2})?$/",
    ),
];

/// PHP `DteRules::TIMBER_HANDLING`.
pub const TIMBER_HANDLING: Rules = &[
    ("conaf_plan_code", r"required|string|max:40"),
    ("destination_block", r"nullable|integer|min:1|max_digits:6"),
    (
        "destination_commune",
        r"nullable|integer|min:1|max_digits:6",
    ),
    ("destination_latitude", r"nullable|string|max:30"),
    ("destination_longitude", r"nullable|string|max:30"),
    (
        "destination_property",
        r"nullable|integer|min:1|max_digits:6",
    ),
    ("logging_notice", r"nullable|string|max:40"),
    ("origin_block", r"required|integer|min:1|max_digits:6"),
    ("origin_commune", r"required|integer|min:1|max_digits:6"),
    ("origin_latitude", r"required|string|max:30"),
    ("origin_longitude", r"required|string|max:30"),
    ("origin_property", r"required|integer|min:1|max_digits:6"),
    ("reference_system", r"required|integer|min:1|max_digits:1"),
];

/// PHP `DteRules::TOTALS`.
pub const TOTALS: Rules = &[
    ("exempt", r"nullable|integer|min:0|max_digits:18"),
    ("net", r"nullable|integer|min:0|max_digits:18"),
    ("non_billable", r"nullable|integer|max_digits:18"),
    ("tax", r"nullable|integer|min:0|max_digits:18"),
    ("taxes", r"nullable|array|max:20"),
    ("taxes.*", r"integer|min:0|max_digits:18"),
    ("total", r"required|integer|min:0|max_digits:18"),
];

/// PHP `DteRules::TRANSPORT`.
pub const TRANSPORT: Rules = &[
    (
        "arrival_at",
        r"nullable|date|date_format:Y-m-d H:i:s|after_or_equal:2003-04-01 00:00:00|before_or_equal:2050-12-31 23:59:59",
    ),
    ("carrier_rut", r"nullable|sii_rut"),
    (
        "departure_at",
        r"nullable|date|date_format:Y-m-d H:i:s|after_or_equal:2003-04-01 00:00:00|before_or_equal:2050-12-31 23:59:59",
    ),
    ("destination_address", r"nullable|string|max:70"),
    ("destination_city", r"nullable|string|max:20"),
    ("destination_commune", r"nullable|string|max:20"),
    ("driver_name", r"nullable|string|max:30"),
    ("driver_rut", r"nullable|sii_rut"),
    ("trailer_plate", r"nullable|string|max:8"),
    ("vehicle_plate", r"nullable|string|max:8"),
];
/// Every payload block column paired with the table that constrains it.
pub const BLOCKS: &[(&str, Rules)] = &[
    ("header_id_doc", HEADER_ID_DOC),
    ("header_issuer", ISSUER),
    ("header_receiver", RECEIVER),
    ("header_transport", TRANSPORT),
    ("header_totals", TOTALS),
    ("header_other_currency", HEADER_OTHER_CURRENCY),
    ("detail_items", DETAIL_ITEMS),
    ("subtotals", SUBTOTALS),
    ("global_modifiers", GLOBAL_MODIFIERS),
    ("references", REFERENCES),
    ("commissions", COMMISSIONS),
    ("emission_georef", EMISSION_GEOREF),
    ("timber_handling", TIMBER_HANDLING),
];

/// Blocks a document cannot be built without.
const REQUIRED_BLOCKS: &[&str] = &[
    "header_id_doc",
    "header_issuer",
    "header_receiver",
    "header_totals",
    "detail_items",
];

/// Checks `data` against a constraint table.
///
/// An absent field only fails `required` and `present`; a `null` or empty field also skips the
/// remaining rules unless it is required.
///
/// # Errors
///
/// Returns an [`InvalidInput`] keyed by the concrete field path, such as `items.0.name`.
pub fn check(data: &Value, rules: Rules) -> Result<(), InvalidInput> {
    let mut errors = InvalidInput::new();

    check_into(&mut errors, "", data, rules);

    finish(errors)
}

/// Checks a whole document: the required blocks first, then every block that is present.
///
/// The counterpart of the PHP `DocumentValidator`; `blocks` is keyed by payload column.
///
/// # Errors
///
/// Returns an [`InvalidInput`] keyed by `column.path`.
pub fn check_document(blocks: &Value) -> Result<(), InvalidInput> {
    let mut errors = InvalidInput::new();

    for column in REQUIRED_BLOCKS {
        let block = blocks.get(*column).unwrap_or(&Value::Null);
        let is_filled_array = (block.is_array() || block.is_object()) && !is_blank(block);

        if !is_filled_array {
            fail(&mut errors, column, "is required and must be an array");
        }
    }

    for (column, rules) in BLOCKS {
        if let Some(block) = blocks.get(*column).filter(|block| !block.is_null()) {
            check_into(&mut errors, &format!("{column}."), block, rules);
        }
    }

    finish(errors)
}

/// Turns the collected messages into a result.
fn finish(errors: InvalidInput) -> Result<(), InvalidInput> {
    if errors.is_empty() {
        return Ok(());
    }

    Err(errors)
}

/// Records "The `key` field `message`." under `key`.
pub(crate) fn fail(errors: &mut InvalidInput, key: &str, message: impl Display) {
    errors.add(key, format!("The {key} field {message}."));
}

/// Runs a table over `data`, prefixing every reported key.
fn check_into(errors: &mut InvalidInput, prefix: &str, data: &Value, rules: Rules) {
    for (path, rule) in rules {
        let segments: Vec<&str> = path.split('.').collect();
        let mut targets = Vec::new();

        expand(Some(data), &segments, prefix.to_owned(), &mut targets);

        for (key, value) in targets {
            if let Some(message) = broken_rule(value, rule) {
                fail(errors, &key, message);
            }
        }
    }
}

/// Resolves a path with `*` wildcards into the concrete keys it names, with their values.
///
/// A wildcard over a missing or scalar value names nothing; a missing literal segment still names
/// its key, so `required` can report it.
fn expand<'a>(
    value: Option<&'a Value>,
    segments: &[&str],
    key: String,
    targets: &mut Vec<(String, Option<&'a Value>)>,
) {
    let Some((segment, rest)) = segments.split_first() else {
        targets.push((key.trim_end_matches('.').to_owned(), value));
        return;
    };

    if *segment != "*" {
        let child = value.and_then(|value| value.get(*segment));
        expand(child, rest, format!("{key}{segment}."), targets);
        return;
    }

    match value {
        Some(Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                expand(Some(item), rest, format!("{key}{index}."), targets);
            }
        }
        Some(Value::Object(entries)) => {
            for (name, item) in entries {
                expand(Some(item), rest, format!("{key}{name}."), targets);
            }
        }
        _ => {}
    }
}

/// Returns whether a value counts as not filled in: `null`, `""`, `[]` or `{}`.
fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(entries) => Map::is_empty(entries),
        _ => false,
    }
}

/// Returns the message of the first rule `value` breaks, if any.
fn broken_rule(value: Option<&Value>, rules: &str) -> Option<String> {
    let has = |name: &str| rules.split('|').any(|rule| rule == name);

    let Some(value) = value else {
        return (has("required") || has("present")).then(|| "is required".to_owned());
    };

    if is_blank(value) && !has("present") {
        return has("required").then(|| "is required".to_owned());
    }

    let is_numeric = has("integer") || has("numeric");

    rules
        .split('|')
        .find_map(|rule| breaks(value, rule, is_numeric))
}

/// Returns the message when `value` breaks a single rule.
fn breaks(value: &Value, rule: &str, is_numeric: bool) -> Option<String> {
    let (name, argument) = rule.split_once(':').unwrap_or((rule, ""));
    let text = scalar_text(value);
    let number = text.parse::<f64>().ok().filter(|number| number.is_finite());

    // The size Laravel compares: the number itself, the characters of a text, or the elements.
    let size = || match value {
        _ if is_numeric => number.unwrap_or_default(),
        Value::Array(items) => items.len() as f64,
        Value::Object(entries) => entries.len() as f64,
        _ => text.chars().count() as f64,
    };
    let limit = || argument.parse::<f64>().unwrap_or_default();

    let (passes, message) = match name {
        "string" => (value.is_string(), "must be a string".to_owned()),
        "integer" => (
            number.is_some_and(|number| number.fract() == 0.0),
            "must be an integer".to_owned(),
        ),
        "numeric" => (number.is_some(), "must be a number".to_owned()),
        "boolean" => (
            value.is_boolean() || matches!(text.as_str(), "0" | "1"),
            "must be true or false".to_owned(),
        ),
        "array" => (
            value.is_array() || value.is_object(),
            "must be an array".to_owned(),
        ),
        "email" => (is_email(&text), "must be a valid email address".to_owned()),
        "date" => (
            is_date(&text, "Y-m-d") || is_date(&text, "Y-m-d H:i:s"),
            "must be a valid date".to_owned(),
        ),
        "date_format" => (
            is_date(&text, argument),
            format!("must match the format {argument}"),
        ),
        // Both bounds share the value's format, so text order is date order.
        "after_or_equal" => (
            text.as_str() >= argument,
            format!("must be a date after or equal to {argument}"),
        ),
        "before_or_equal" => (
            text.as_str() <= argument,
            format!("must be a date before or equal to {argument}"),
        ),
        "sii_rut" => (
            Rut::parse(&text).is_ok_and(|rut| rut.is_valid()),
            "is not a valid RUT".to_owned(),
        ),
        "min" => (size() >= limit(), format!("must be at least {argument}")),
        "max" => (
            size() <= limit(),
            format!("must not be greater than {argument}"),
        ),
        // The sign does not count: SII totals such as MontoNF are signed in the XSD.
        "max_digits" => (
            text.trim_start_matches('-').len() as f64 <= limit(),
            format!("must not have more than {argument} digits"),
        ),
        "in" => (
            argument.split(',').any(|option| option == text),
            "is not one of the allowed values".to_owned(),
        ),
        // The only patterns in the tables bound the fraction digits: `/^\d+(\.\d{1,N})?$/`.
        "regex" => {
            let digits = fraction_bound(argument);
            let fraction = text
                .split_once('.')
                .map_or(0, |(_, fraction)| fraction.len());
            let is_unsigned = number.is_some_and(|number| number >= 0.0);

            (
                is_unsigned && fraction <= digits,
                format!("must have at most {digits} decimal places"),
            )
        }
        _ => return None,
    };

    (!passes).then_some(message)
}

/// Returns the text a scalar is compared as; whole floats lose their `.0`, as in PHP.
fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() => float.to_string(),
            _ => number.to_string(),
        },
        Value::Bool(flag) => u8::from(*flag).to_string(),
        _ => String::new(),
    }
}

/// Reads the `N` of `\d{1,N}` out of a fraction-digits pattern.
fn fraction_bound(pattern: &str) -> usize {
    pattern
        .split_once("{1,")
        .and_then(|(_, rest)| rest.split_once('}'))
        .and_then(|(digits, _)| digits.parse().ok())
        .unwrap_or_default()
}

/// Returns whether `text` is a real calendar value written exactly in `format`.
fn is_date(text: &str, format: &str) -> bool {
    match format {
        "Y-m-d" => text.len() == 10 && text.parse::<Date>().is_ok(),
        "Y-m-d H:i:s" => {
            text.len() == 19 && text.as_bytes()[10] == b' ' && text.parse::<DateTime>().is_ok()
        }
        _ => false,
    }
}

/// Returns whether `text` looks like `local@domain` without spaces.
fn is_email(text: &str) -> bool {
    text.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && !domain.contains('@')
            && !text.contains(char::is_whitespace)
    })
}
