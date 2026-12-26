/// Define an enum plus a `pub const ALL: &'static [Self]` listing every variant,
/// so the variant list appears once instead of twice. Keeps the const slice
/// while removing the manual repetition.
///
/// Helper for your domain enums; the allow silences the unused warning until
/// your first enum uses it.
#[allow(unused_macros)]
macro_rules! enum_with_all {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$vmeta:meta])*
                $variant:ident
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis enum $name {
            $(
                $(#[$vmeta])*
                $variant,
            )*
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$($name::$variant,)*];
        }
    };
}

pub mod sql_enum;
