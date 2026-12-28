//! The renderer bound when the application binds none of its own.

use std::sync::Arc;

use async_trait::async_trait;

use crate::contracts::PdfRenderer;

/// Returns the renderer of the enabled features.
pub(crate) fn default_renderer() -> Arc<dyn PdfRenderer> {
    #[cfg(feature = "pdf")]
    {
        Arc::new(FulgurRenderer)
    }
    #[cfg(not(feature = "pdf"))]
    {
        Arc::new(NoRenderer)
    }
}

/// Refuses to render: the `pdf` feature is off and the application bound no renderer.
#[cfg(not(feature = "pdf"))]
struct NoRenderer;

#[cfg(not(feature = "pdf"))]
#[async_trait]
impl PdfRenderer for NoRenderer {
    async fn render(&self, _html: &str) -> laravel::Result<Vec<u8>> {
        Err(crate::error::DteError::PdfUnavailable.into())
    }
}

/// Renders Letter pages in pure Rust. Text uses the fonts installed on the machine.
///
/// Fulgur does not load `data:` images, so every PNG data URI of the HTML becomes a named asset.
#[cfg(feature = "pdf")]
#[derive(Debug, Clone, Copy, Default)]
pub struct FulgurRenderer;

#[cfg(feature = "pdf")]
#[async_trait]
impl PdfRenderer for FulgurRenderer {
    async fn render(&self, html: &str) -> laravel::Result<Vec<u8>> {
        let (html, images) = extract_images(html);

        // Layout is synchronous work that would stall the async runtime.
        let pdf = laravel::task::spawn_blocking(move || {
            let mut assets = fulgur::AssetBundle::new();

            for (name, png) in images {
                assets.add_image(name, png);
            }

            fulgur::Engine::builder()
                .page_size(fulgur::PageSize::LETTER)
                .margin(fulgur::Margin::uniform_mm(8.0))
                .assets(assets)
                .build()
                .render(&html)
        })
        .await??;

        Ok(pdf)
    }
}

/// Replaces each base64 PNG data URI with an asset name and returns the decoded images.
#[cfg(feature = "pdf")]
fn extract_images(html: &str) -> (String, Vec<(String, Vec<u8>)>) {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    const PREFIX: &str = "data:image/png;base64,";

    // MiniJinja escapes every `/`, which would hide the URI from the search below.
    let html = html.replace("&#x2f;", "/");
    let mut parts = html.split(PREFIX);
    let mut output = parts.next().unwrap_or_default().to_owned();
    let mut images = Vec::new();

    // Each part starts with a base64 payload that ends at the first byte outside its alphabet.
    for part in parts {
        let end = part
            .find(|character: char| {
                !(character.is_ascii_alphanumeric() || "+/=".contains(character))
            })
            .unwrap_or(part.len());
        let (payload, rest) = part.split_at(end);

        match STANDARD.decode(payload) {
            Ok(png) if !png.is_empty() => {
                let name = format!("dte-image-{}.png", images.len());
                output.push_str(&name);
                images.push((name, png));
            }
            _ => {
                output.push_str(PREFIX);
                output.push_str(payload);
            }
        }

        output.push_str(rest);
    }

    (output, images)
}

#[cfg(all(test, feature = "pdf"))]
mod tests {
    use super::extract_images;

    #[test]
    fn data_uris_become_named_assets_and_broken_ones_stay() {
        let (html, images) = extract_images(
            r#"<img src="data:image&#x2f;png;base64,aGk="><img src="data:image/png;base64,!">"#,
        );

        assert_eq!(
            html,
            r#"<img src="dte-image-0.png"><img src="data:image/png;base64,!">"#
        );
        assert_eq!(images, [("dte-image-0.png".to_owned(), b"hi".to_vec())]);
    }
}
