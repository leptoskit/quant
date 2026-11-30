//! OpenAI-compatible HTTP calls to the loopback model endpoints.

use std::time::Duration;

use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::Method;
use hyper::Request;
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde::Serialize;

use crate::endpoint::ModelEndpoint;

/// A model call failed: the endpoint could not be reached, timed out, or
/// answered unusably. The message is for logs, never for agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelError(pub String);

/// How long an endpoint may take to answer.
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Serialize)]
struct EmbedRequest<'a> {
	model: &'a str,
	input: &'a [&'a str],
}

#[derive(Deserialize)]
struct EmbedResponse {
	data: Vec<EmbedItem>,
}

#[derive(Deserialize)]
struct EmbedItem {
	embedding: Vec<f32>,
}

#[derive(Serialize)]
struct ChatMessageReq<'a> {
	role: &'static str,
	content: &'a str,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
	model: &'a str,
	messages: [ChatMessageReq<'a>; 1],
	temperature: f32,
}

#[derive(Deserialize)]
struct ChatResponse {
	choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
	message: ChatMessageResp,
}

#[derive(Deserialize)]
struct ChatMessageResp {
	content: String,
}

/// Reusable HTTP/1.1 keep-alive client for one loopback [`ModelEndpoint`].
pub(crate) struct ModelClient {
	address: String,
	sender: Option<hyper::client::conn::http1::SendRequest<Full<hyper::body::Bytes>>>,
}

impl ModelClient {
	pub(crate) fn new(endpoint: &ModelEndpoint) -> Self {
		Self {
			address: endpoint.address(),
			sender: None,
		}
	}

	async fn connect(&mut self) -> Result<(), ModelError> {
		let stream = tokio::net::TcpStream::connect(&self.address)
			.await
			.map_err(|error| {
				ModelError(format!(
					"cannot reach the model endpoint {}: {error}",
					self.address
				))
			})?;
		let _ = stream.set_nodelay(true);
		let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
			.await
			.map_err(|error| ModelError(error.to_string()))?;
		tokio::spawn(async move {
			let _ = connection.await;
		});
		self.sender = Some(sender);
		Ok(())
	}

	async fn send_once(
		&mut self,
		path: &str,
		bytes: hyper::body::Bytes,
	) -> Result<hyper::Response<hyper::body::Incoming>, ModelError> {
		if self
			.sender
			.as_ref()
			.is_none_or(hyper::client::conn::http1::SendRequest::is_closed)
		{
			self.connect().await?;
		}
		let request = Request::builder()
			.method(Method::POST)
			.uri(path)
			.header("host", &self.address)
			.header("content-type", "application/json")
			.header("connection", "keep-alive")
			.body(Full::new(bytes))
			.map_err(|error| ModelError(error.to_string()))?;
		let sender = self.sender.as_mut().expect("connected above");
		tokio::time::timeout(TIMEOUT, sender.send_request(request))
			.await
			.map_err(|_| ModelError("the model endpoint timed out".into()))?
			.map_err(|error| ModelError(error.to_string()))
	}

	async fn post_typed<Req: Serialize, Resp: serde::de::DeserializeOwned>(
		&mut self,
		path: &str,
		body: &Req,
	) -> Result<Resp, ModelError> {
		let bytes = hyper::body::Bytes::from(
			serde_json::to_vec(body).map_err(|error| ModelError(error.to_string()))?,
		);
		let reused = self.sender.is_some();
		let response = match self.send_once(path, bytes.clone()).await {
			Ok(response) => response,
			Err(_) if reused => {
				self.sender = None;
				self.send_once(path, bytes).await?
			}
			Err(error) => return Err(error),
		};
		let status = response.status();
		let body = tokio::time::timeout(TIMEOUT, response.into_body().collect())
			.await
			.map_err(|_| ModelError("the model endpoint timed out".into()))?
			.map_err(|error| ModelError(error.to_string()))?
			.to_bytes();
		if !status.is_success() {
			return Err(ModelError(format!("the model endpoint answered {status}")));
		}
		serde_json::from_slice(&body)
			.map_err(|error| ModelError(format!("bad answer from the model endpoint: {error}")))
	}

	pub(crate) async fn embed(
		&mut self,
		model: &str,
		texts: &[&str],
	) -> Result<Vec<Vec<f32>>, ModelError> {
		let answer: EmbedResponse = self
			.post_typed(
				"/v1/embeddings",
				&EmbedRequest {
					model,
					input: texts,
				},
			)
			.await?;
		let vectors: Vec<Vec<f32>> = answer.data.into_iter().map(|item| item.embedding).collect();
		if vectors.len() != texts.len() {
			return Err(ModelError(format!(
				"the embedding endpoint returned {} vectors for {} texts",
				vectors.len(),
				texts.len()
			)));
		}
		Ok(vectors)
	}

	pub(crate) async fn chat(&mut self, model: &str, prompt: &str) -> Result<String, ModelError> {
		let answer: ChatResponse = self
			.post_typed(
				"/v1/chat/completions",
				&ChatRequest {
					model,
					messages: [ChatMessageReq {
						role: "user",
						content: prompt,
					}],
					temperature: 0.0,
				},
			)
			.await?;
		answer
			.choices
			.into_iter()
			.next()
			.map(|choice| choice.message.content)
			.ok_or_else(|| ModelError("the chat answer has no message content".into()))
	}
}

/// Embed `texts` with the endpoint's `/v1/embeddings` call, one vector per
/// text in the same order.
pub async fn embed(
	endpoint: &ModelEndpoint,
	model: &str,
	texts: &[&str],
) -> Result<Vec<Vec<f32>>, ModelError> {
	ModelClient::new(endpoint).embed(model, texts).await
}

/// Ask `model` one user message and return the assistant's text.
pub async fn chat(
	endpoint: &ModelEndpoint,
	model: &str,
	prompt: &str,
) -> Result<String, ModelError> {
	ModelClient::new(endpoint).chat(model, prompt).await
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn embed_future_is_send() {
		fn assert_send<T: Send>(_: T) {}
		let endpoint = ModelEndpoint::parse("http://127.0.0.1:9").unwrap();
		assert_send(embed(&endpoint, "m", &["x"]));
		assert_send(chat(&endpoint, "m", "hello"));
	}
}
