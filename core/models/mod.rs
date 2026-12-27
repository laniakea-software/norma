/// Define an enum plus a `pub const ALL: &'static [Self]` listing every variant,
/// so the variant list appears once instead of twice. Keeps the const slice
/// while removing the manual repetition.
///
/// Helper for your domain enums.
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

pub mod api_key;
pub mod sql_enum;
