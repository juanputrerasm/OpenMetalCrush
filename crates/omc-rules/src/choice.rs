//! A small helper for the settings' string choices: an enum stored as the id OpenMTM2 stores (`"enhanced"`,
//! `"fxaa"`...), with every id in Options' order. Not a port of one JS file: the JS keeps these as plain strings.

/// Declares a choice enum: `Name { Variant = "id", ... }`, the first variant the default.
#[macro_export]
macro_rules! choice_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $first:ident = $first_id:literal $(, $variant:ident = $id:literal)* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
        $vis enum $name {
            #[default]
            #[serde(rename = $first_id)]
            $first,
            $(#[serde(rename = $id)] $variant,)*
        }

        impl $name {
            /// Every choice, in Options' order.
            pub const ALL: &'static [$name] = &[$name::$first $(, $name::$variant)*];

            /// The id stored in the settings.
            pub fn as_str(self) -> &'static str {
                match self {
                    $name::$first => $first_id,
                    $($name::$variant => $id,)*
                }
            }

            /// The choice of an id, `None` for one that is not a choice.
            pub fn parse(id: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|c| c.as_str() == id)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}
