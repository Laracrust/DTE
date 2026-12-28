use crate::casts::HeaderTotals;
use crate::config::DteConfig;
use crate::data::{GlobalModifierData, Item, Taxes};
use crate::enums::{DteType, SiiTaxes};

/// Computes the amounts of a document in whole pesos.
///
/// Draft recalculation and the builders share it, so a draft and a built document agree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TotalsCalculator {
    iva: f64,
}

impl TotalsCalculator {
    /// Uses `iva` as the IVA fraction, such as `0.19`.
    #[must_use]
    pub fn new(iva: f64) -> Self {
        Self { iva }
    }

    /// Uses the configured IVA rate.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidIvaRate`](crate::DteError::InvalidIvaRate) when the rate is
    /// outside 1 to 100.
    pub fn from_config() -> laravel::Result<Self> {
        let config = laravel::config();

        Ok(Self::new(config.section::<DteConfig>().iva_decimal()?))
    }

    /// Totals the items and global modifiers. `base` replaces the sums of the items for builders
    /// that keep running totals; `exempt_override` replaces the exempt sum of an exempt invoice.
    /// `non_billable` is left at zero.
    #[must_use]
    pub fn calculate(
        &self,
        items: &[Item],
        modifiers: &[GlobalModifierData],
        document_type: DteType,
        exempt_override: Option<i64>,
        base: Option<&HeaderTotals>,
    ) -> HeaderTotals {
        let taxes = aggregate_taxes(items);

        if document_type == DteType::InvoiceExempt {
            let exempt = exempt_override.unwrap_or_else(|| sum(items, |_| true));

            return HeaderTotals {
                exempt,
                total: exempt,
                taxes,
                ..HeaderTotals::default()
            };
        }

        let (mut net, mut exempt, mut tax) = match base {
            Some(base) => (base.net, base.exempt, base.tax),
            None => {
                let taxable = sum(items, |item| !item.exempt);
                let exempt = sum(items, |item| item.exempt);

                // Receipt prices include IVA. PHP's recalculation adds it again.
                if document_type == DteType::Receipt {
                    let net = (taxable as f64 / (1.0 + self.iva)).round() as i64;

                    (net, exempt, taxable - net)
                } else {
                    (taxable, exempt, self.tax_for(taxable, document_type))
                }
            }
        };

        for modifier in modifiers {
            let source = if modifier.target == 1 { exempt } else { net };
            let value = if modifier.value_type == "%" {
                (source as f64 * (modifier.value / 100.0)).round() as i64
            } else {
                modifier.value.round() as i64
            };
            let effect = if modifier.kind == "D" { -value } else { value };

            if modifier.target == 1 {
                exempt += effect;
            } else {
                net += effect;
            }
        }

        if !modifiers.is_empty() {
            tax = self.tax_for(net, document_type);
        }

        let retentions: i64 = items
            .iter()
            .flat_map(|item| item.taxes.iter())
            .map(|(code, amount)| {
                if SiiTaxes::is_retention(code) {
                    -amount
                } else {
                    amount
                }
            })
            .sum();

        HeaderTotals {
            net,
            exempt,
            tax,
            total: net + exempt + tax + retentions,
            taxes,
            non_billable: 0,
        }
    }

    /// IVA on `net`; exempt documents pay none.
    fn tax_for(&self, net: i64, document_type: DteType) -> i64 {
        if matches!(
            document_type,
            DteType::InvoiceExempt | DteType::ExemptReceipt
        ) {
            return 0;
        }

        (net as f64 * self.iva).round() as i64
    }
}

/// Adds the amounts of the items `keep` accepts.
fn sum(items: &[Item], keep: impl Fn(&Item) -> bool) -> i64 {
    items
        .iter()
        .filter(|item| keep(item))
        .map(Item::calculate_amount)
        .sum()
}

/// Adds the additional taxes of every item by code.
fn aggregate_taxes(items: &[Item]) -> Taxes {
    let mut taxes: Vec<(u32, i64)> = Vec::new();

    for (code, amount) in items.iter().flat_map(|item| item.taxes.iter()) {
        match taxes.iter_mut().find(|(known, _)| *known == code) {
            Some(entry) => entry.1 += amount,
            None => taxes.push((code, amount)),
        }
    }

    taxes.into_iter().collect()
}
