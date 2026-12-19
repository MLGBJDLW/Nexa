//! Bounds for provider model discovery. Reject incomplete inventories before
//! they can replace a good catalog or authorize inputs on a local route.

use crate::error::CoreError;
use serde::de::{DeserializeOwned, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

const MAX_BYTES: usize = 8 * 1024 * 1024;
// A descriptor alone occupies 752 bytes on x64, before any owned strings.
// Apply the same byte budget to the projected table as to the decoded JSON.
pub(super) const MAX_MODELS: usize = MAX_BYTES / size_of::<crate::model_catalog::ModelDescriptor>();

#[derive(Default)]
pub(super) struct CatalogBudget {
    bytes: usize,
}

impl CatalogBudget {
    /// Count decoded bytes across pages, including chunked and compressed bodies.
    pub(super) async fn json<T: DeserializeOwned>(
        &mut self,
        mut response: reqwest::Response,
    ) -> Result<T, CoreError> {
        let too_large = || CoreError::Llm(format!("Model catalog exceeds {MAX_BYTES} bytes"));
        if response
            .content_length()
            .is_some_and(|length| length > (MAX_BYTES - self.bytes) as u64)
        {
            return Err(too_large());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            super::transport::classify_http_error(&error, "Failed to read model catalog")
        })? {
            if chunk.len() > MAX_BYTES - self.bytes {
                return Err(too_large());
            }
            self.bytes += chunk.len();
            body.extend_from_slice(&chunk);
        }
        // Unexpected fields can contain arbitrary server output, including keys.
        serde_json::from_slice(&body).map_err(|_| {
            CoreError::Llm(format!("Invalid model catalog. Check the response format and limit the listing to {MAX_MODELS} model descriptors."))
        })
    }
}

/// A compact JSON array of tiny entries can expand many times over in memory.
/// Stop decoding at the limit, before building descriptors or resolving aliases.
pub(super) fn model_rows<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Rows<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Rows<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "at most {MAX_MODELS} models")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut rows = Vec::new();
            while let Some(row) = seq.next_element()? {
                if rows.len() == MAX_MODELS {
                    return Err(serde::de::Error::invalid_length(MAX_MODELS + 1, &self));
                }
                rows.push(row);
            }
            Ok(rows)
        }
    }
    deserializer.deserialize_seq(Rows(std::marker::PhantomData))
}

#[cfg(test)]
#[tokio::test]
async fn local_model_catalog_rejects_oversized_pages_with_or_without_length() {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/models", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for response in [
            "Content-Length: 2\r\n\r\n[]",
            "Content-Length: 3\r\n\r\n",
            "Transfer-Encoding: chunked\r\n\r\n1\r\n[\r\n2\r\n0]\r\n0\r\n\r\n",
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            super::test_http::read_body(&mut socket).await.unwrap();
            socket
                .write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n{response}").as_bytes())
                .await
                .unwrap();
        }
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut budget = CatalogBudget {
        bytes: MAX_BYTES - 4,
    };
    let page = client.get(&url).send().await.unwrap();
    assert!(budget.json::<Vec<u8>>(page).await.unwrap().is_empty());
    for _ in 0..2 {
        let page = client.get(&url).send().await.unwrap();
        assert!(
            matches!(budget.json::<Vec<u8>>(page).await, Err(CoreError::Llm(message)) if message.contains("exceeds"))
        );
    }
    server.await.unwrap();
}
