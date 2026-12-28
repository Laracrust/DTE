//! What a global discount or surcharge applies to.

code_enum! {
    /// The amounts a global modifier changes.
    #[derive(Default)]
    ModifierTarget {
        /// The taxable items.
        #[default]
        Default = 0,
        /// The exempt items.
        Exempt = 1,
        /// The non-billable items.
        NonBillable = 2,
    }
}
