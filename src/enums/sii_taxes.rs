//! Additional taxes and retentions.

code_enum! {
    /// An additional tax or retention, by SII code.
    SiiTaxes {
        /// SII code 14.
        VatCommercializationMargin = 14,
        /// SII code 15.
        VatTotalRetained = 15,
        /// SII code 16.
        VatPartialRetained = 16,
        /// SII code 17.
        VatAnticipatedMeatSlaughter = 17,
        /// SII code 18.
        VatAnticipatedMeat = 18,
        /// SII code 19.
        VatAnticipatedFlour = 19,
        /// SII code 23.
        AdditionalTaxGoldJewelryFurs = 23,
        /// SII code 24.
        TaxLiquorsPiscoDistillates = 24,
        /// SII code 25.
        TaxWines = 25,
        /// SII code 26.
        TaxBeersAlcoholicBeverages = 26,
        /// SII code 27.
        TaxNonAlcoholicMineralBeverages = 27,
        /// SII code 28.
        SpecificTaxDiesel = 28,
        /// SII code 30.
        VatRetainedLegumes = 30,
        /// SII code 31.
        VatRetainedWildProducts = 31,
        /// SII code 32.
        VatRetainedLivestock = 32,
        /// SII code 33.
        VatRetainedWood = 33,
        /// SII code 34.
        VatRetainedWheat = 34,
        /// SII code 35.
        SpecificTaxGasoline = 35,
        /// SII code 36.
        VatRetainedRice = 36,
        /// SII code 37.
        VatRetainedHydrobiologicals = 37,
        /// SII code 38.
        VatRetainedScrapMetal = 38,
        /// SII code 39.
        VatRetainedPpa = 39,
        /// SII code 40.
        VatRetainedOptional = 40,
        /// SII code 41.
        VatRetainedConstruction = 41,
        /// SII code 42.
        Retained42 = 42,
        /// SII code 43.
        Retained43 = 43,
        /// SII code 44.
        AdditionalTaxRugsCaviarWeapons = 44,
        /// SII code 45.
        AdditionalTaxPyrotechnics = 45,
        /// SII code 271.
        TaxNonAlcoholicBeveragesHighSugar = 271,
    }
}

impl SiiTaxes {
    /// Returns whether the receiver retains it, so it lowers the total.
    #[must_use]
    pub const fn is_retained(self) -> bool {
        matches!(
            self,
            Self::VatCommercializationMargin
                | Self::VatTotalRetained
                | Self::VatPartialRetained
                | Self::VatAnticipatedMeatSlaughter
                | Self::VatAnticipatedMeat
                | Self::VatAnticipatedFlour
                | Self::VatRetainedLegumes
                | Self::VatRetainedWildProducts
                | Self::VatRetainedLivestock
                | Self::VatRetainedWood
                | Self::VatRetainedWheat
                | Self::VatRetainedRice
                | Self::VatRetainedHydrobiologicals
                | Self::VatRetainedScrapMetal
                | Self::VatRetainedPpa
                | Self::VatRetainedOptional
                | Self::VatRetainedConstruction
                | Self::Retained42
                | Self::Retained43
        )
    }

    /// Returns whether the code names a retention; unknown codes do not.
    #[must_use]
    pub const fn is_retention(code: u32) -> bool {
        match Self::from_code(code) {
            Some(tax) => tax.is_retained(),
            None => false,
        }
    }
}
