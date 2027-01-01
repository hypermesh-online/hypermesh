// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! A payment provider that is a program of the owner's.
//!
//! The node runs `<program> <question>`, writes JSON to its standard input and reads JSON from its
//! standard output. The keys to an account are the program's own affair; the node never sees them.
//!
//! | Question | Input | Answer |
//! |---|---|---|
//! | `describe` | | `{"name": "My bank", "money": true}` |
//! | `pay` | `{"payment": …}` | `{"moved": …}` or `{"refused": "why"}` |
//! | `paid` | `{"payment": …}` | `{"moved": …}`, or `{"moved": null}` if it was never made |
//! | `received` | `{"payment": …, "sent": …}` | `{"moved": …}`, or `{"moved": null}` if nothing came yet |
//!
//! `payment` is a [`Payment`], `sent` and `moved` are a [`Movement`]. A program that ends with an
//! error, answers something else or takes longer than a minute has not said what became of the
//! money; the node asks `paid` later.

use std::path::{Path, PathBuf};
use std::process::Stdio;
#[cfg(unix)]
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::timeout;

use crate::provider::{Movement, Payment, PaymentProvider, ProviderError};

#[cfg(unix)]
pub mod teller;

/// How long a program may take to answer.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(60);
const LARGEST_ANSWER: u64 = 64 * 1024;

#[derive(Debug, Clone)]
pub struct Program {
    path: PathBuf,
    name: String,
    money: bool,
    answer_within: Duration,
    #[cfg(unix)]
    teller: Option<Arc<teller::Teller>>,
}

#[derive(Serialize)]
struct Asked<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    payment: Option<&'a Payment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sent: Option<&'a Movement>,
}

#[derive(Deserialize)]
struct Description {
    name: String,
    money: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Moved(Option<Movement>),
    Refused(String),
}

impl Program {
    /// Ask the program at `path` who it is.
    pub async fn open(path: &Path) -> Result<Self, ProviderError> {
        Self::at(path).introduced().await
    }

    /// The same, but this process runs nothing: `teller` does, and `path` is the program it runs.
    #[cfg(unix)]
    pub async fn open_through(
        path: &Path,
        teller: Arc<teller::Teller>,
    ) -> Result<Self, ProviderError> {
        let program = Self {
            teller: Some(teller),
            // The teller says so itself when the program takes too long.
            answer_within: ANSWER_WITHIN + Duration::from_secs(5),
            ..Self::at(path)
        };
        program.introduced().await
    }

    fn at(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            name: path.display().to_string(),
            money: true,
            answer_within: ANSWER_WITHIN,
            #[cfg(unix)]
            teller: None,
        }
    }

    async fn introduced(mut self) -> Result<Self, ProviderError> {
        let described: Description = self.ask("describe", None, None).await?;
        let name = described.name.trim();
        if name.is_empty() || name.len() > 64 || name.chars().any(char::is_control) {
            return Err(self.unclear("its name is not 1 to 64 characters"));
        }
        (self.name, self.money) = (name.to_string(), described.money);
        Ok(self)
    }

    async fn ask<A: for<'a> Deserialize<'a>>(
        &self,
        question: &str,
        payment: Option<&Payment>,
        sent: Option<&Movement>,
    ) -> Result<A, ProviderError> {
        let asked = serde_json::to_vec(&Asked { payment, sent }).map_err(|e| self.unclear(e))?;
        let answer = timeout(self.answer_within, self.run(question, &asked))
            .await
            .map_err(|_| self.unclear("it did not answer in time"))??;
        serde_json::from_slice(&answer)
            .map_err(|e| self.unclear(format!("its answer to '{question}' is unreadable: {e}")))
    }

    async fn run(&self, question: &str, input: &[u8]) -> Result<Vec<u8>, ProviderError> {
        #[cfg(unix)]
        if let Some(teller) = &self.teller {
            let answer = teller.ask(question, input).await;
            return answer.map_err(|e| self.unclear(e));
        }
        let answer = start(&self.path, question, input).await;
        answer.map_err(|e| self.unclear(e))
    }

    fn unclear(&self, why: impl std::fmt::Display) -> ProviderError {
        ProviderError::Unclear(format!("{}: {why}", self.path.display()))
    }
}

/// Run the program at `path` once, and return what it says.
async fn start(path: &Path, question: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = Command::new(path)
        .arg(question)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        // A program that needs nothing may have closed it, and that is no error.
        let _ = stdin.write_all(input).await;
    }
    let mut answer = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let mut stdout = stdout.take(LARGEST_ANSWER);
        let read = stdout.read_to_end(&mut answer).await;
        read.map_err(|e| e.to_string())?;
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("'{question}' ended with {status}"));
    }
    Ok(answer)
}

#[async_trait]
impl PaymentProvider for Program {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_money(&self) -> bool {
        self.money
    }

    async fn pay(&self, payment: &Payment) -> Result<Movement, ProviderError> {
        match self.ask("pay", Some(payment), None).await? {
            Answer::Moved(Some(movement)) => Ok(movement),
            Answer::Moved(None) => Err(self.unclear("it neither paid nor refused")),
            Answer::Refused(why) => Err(ProviderError::Refused(why)),
        }
    }

    async fn paid(&self, payment: &Payment) -> Result<Option<Movement>, ProviderError> {
        match self.ask("paid", Some(payment), None).await? {
            Answer::Moved(movement) => Ok(movement),
            Answer::Refused(why) => Err(ProviderError::Refused(why)),
        }
    }

    async fn received(
        &self,
        payment: &Payment,
        sent: &Movement,
    ) -> Result<Option<Movement>, ProviderError> {
        match self.ask("received", Some(payment), Some(sent)).await? {
            Answer::Moved(movement) => Ok(movement),
            Answer::Refused(why) => Err(ProviderError::Refused(why)),
        }
    }
}

#[cfg(all(test, unix))]
#[path = "tests/program.rs"]
mod tests;
