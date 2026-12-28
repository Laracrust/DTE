//! The closed sets of values SII and the package use, with their predicates and Spanish labels.

/// Declares an enum whose variants are stored and serialized as fixed texts.
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident = $value:literal,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[derive(serde::Serialize, serde::Deserialize, laravel::Enum)]
        pub enum $name {
            $($(#[$variant_meta])* #[serde(rename = $value)] $variant,)+
        }

        impl $name {
            /// Returns the text the variant is stored and serialized as.
            #[must_use]
            pub const fn value(self) -> &'static str {
                match self {
                    $(Self::$variant => $value,)+
                }
            }
        }

        impl std::fmt::Display for $name {
            /// Writes [`value`](Self::value).
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.value())
            }
        }
    };
}

/// Declares an enum whose variants are stored and serialized as SII's numeric codes.
macro_rules! code_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident = $code:literal,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, laravel::Enum)]
        pub enum $name {
            $($(#[$variant_meta])* $variant = $code,)+
        }

        impl $name {
            /// Returns the SII code of the variant.
            #[must_use]
            pub const fn code(self) -> u32 {
                self as u32
            }

            /// Returns the variant that has the SII code, if any.
            #[must_use]
            pub const fn from_code(code: u32) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl serde::Serialize for $name {
            /// Writes the SII code.
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_u32(self.code())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            /// Reads the SII code from a number or a numeric text.
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = serde_json::Value::deserialize(deserializer)?;
                let code = value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()));

                code.and_then(|code| u32::try_from(code).ok())
                    .and_then(Self::from_code)
                    .ok_or_else(|| {
                        serde::de::Error::custom(format!(
                            "unknown {} code {value}",
                            stringify!($name)
                        ))
                    })
            }
        }
    };
}

mod aec_status;
mod dte_environment;
mod dte_status;
mod dte_type;
mod envelope_status;
mod iecv_property;
mod iecv_status;
mod iecv_type;
mod inbound_dte_status;
mod modifier_target;
mod rcv_type;
mod reclamo_action;
mod reference_type;
mod sii_auth_state;
mod sii_rut;
mod sii_taxes;
mod token_type;

pub use aec_status::AecStatus;
pub use dte_environment::DteEnvironment;
pub use dte_status::DteStatus;
pub use dte_type::DteType;
pub use envelope_status::EnvelopeStatus;
pub use iecv_property::IecvProperty;
pub use iecv_status::IecvStatus;
pub use iecv_type::IecvType;
pub use inbound_dte_status::InboundDteStatus;
pub use modifier_target::ModifierTarget;
pub use rcv_type::RcvType;
pub use reclamo_action::ReclamoAction;
pub use reference_type::ReferenceType;
pub use sii_auth_state::SiiAuthState;
pub use sii_rut::SiiRut;
pub use sii_taxes::SiiTaxes;
pub use token_type::TokenType;
