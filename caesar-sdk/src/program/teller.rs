// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Runs the owner's program for a node that may start none itself. The teller is a process of its
//! own, begun before the node gives that right up. It knows one program and four questions: whoever
//! breaks into the node can have it run nothing else.
//!
//! They speak over a pair of sockets, in lines of JSON. Several questions can be under way at once.

use std::collections::HashMap;
use std::os::unix::net::UnixStream as Pair;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;
use tokio::sync::oneshot;
use tokio::task::JoinSet;

use super::{start, ANSWER_WITHIN};

const QUESTIONS: [&str; 4] = ["describe", "pay", "paid", "received"];
const LONGEST_LINE: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Question {
    id: u64,
    question: String,
    input: String,
}

#[derive(Serialize, Deserialize)]
struct Told {
    id: u64,
    answer: Result<String, String>,
}

type Waiting = Mutex<HashMap<u64, oneshot::Sender<Result<String, String>>>>;

/// The node's end of the line to it: for [`Program::open_through`](super::Program::open_through).
#[derive(Debug)]
pub struct Teller {
    to: tokio::sync::Mutex<(u64, OwnedWriteHalf)>,
    waiting: Arc<Waiting>,
}

fn open(line: Pair) -> std::io::Result<(OwnedReadHalf, OwnedWriteHalf)> {
    line.set_nonblocking(true)?;
    Ok(UnixStream::from_std(line)?.into_split())
}

/// Hand every answer to the one who asked.
async fn hear(from: OwnedReadHalf, waiting: Arc<Waiting>) {
    let mut from = BufReader::new(from);
    while let Some(told) = next::<Told>(&mut from).await {
        let mut waiting = waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(asker) = waiting.remove(&told.id) {
            let _ = asker.send(told.answer);
        }
    }
    // Whoever still waits hears that there is no answer to come.
    let mut waiting = waiting.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.clear();
}

async fn next<T: for<'a> Deserialize<'a>>(from: &mut BufReader<OwnedReadHalf>) -> Option<T> {
    let mut line = Vec::new();
    let mut from = from.take(LONGEST_LINE);
    from.read_until(b'\n', &mut line).await.ok()?;
    serde_json::from_slice(&line).ok()
}

async fn say(to: &mut OwnedWriteHalf, what: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    to.write_all(&line).await
}

impl Teller {
    /// At the other end of `line` is [`serve`]. Needs a runtime.
    pub fn at(line: Pair) -> std::io::Result<Self> {
        let (from, to) = open(line)?;
        let waiting = Arc::new(Waiting::default());
        tokio::spawn(hear(from, waiting.clone()));
        let to = tokio::sync::Mutex::new((0, to));
        Ok(Self { to, waiting })
    }

    pub(super) async fn ask(&self, question: &str, input: &[u8]) -> Result<Vec<u8>, String> {
        let gone = "what runs it is gone: restart the node";
        let (asker, answer) = oneshot::channel();
        {
            let mut to = self.to.lock().await;
            to.0 += 1;
            let question = Question {
                id: to.0,
                question: question.to_string(),
                input: String::from_utf8_lossy(input).into_owned(),
            };
            let waiting = || self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            waiting().insert(question.id, asker);
            say(&mut to.1, &question).await.map_err(|_| gone)?;
        }
        answer.await.map_err(|_| gone)?.map(String::into_bytes)
    }
}

/// Be the teller: run `program` for whoever asks at `line`, until that end is closed. What was begun
/// by then is not cut off, as it may be a payment.
pub async fn serve(line: Pair, program: PathBuf) -> std::io::Result<()> {
    let (from, to) = open(line)?;
    let (mut from, to) = (BufReader::new(from), Arc::new(tokio::sync::Mutex::new(to)));
    let mut under_way = JoinSet::new();
    while let Some(asked) = next::<Question>(&mut from).await {
        let (to, program) = (to.clone(), program.clone());
        under_way.spawn(async move {
            let answer = run(&program, &asked).await;
            let told = Told {
                id: asked.id,
                answer,
            };
            let _ = say(&mut *to.lock().await, &told).await;
        });
        while under_way.try_join_next().is_some() {}
    }
    while under_way.join_next().await.is_some() {}
    Ok(())
}

async fn run(program: &std::path::Path, asked: &Question) -> Result<String, String> {
    if !QUESTIONS.contains(&asked.question.as_str()) {
        return Err(format!("nobody asks a program '{}'", asked.question));
    }
    let answer = start(program, &asked.question, asked.input.as_bytes());
    let answer = tokio::time::timeout(ANSWER_WITHIN, answer).await;
    let answer = answer.map_err(|_| "it did not answer in time")??;
    String::from_utf8(answer).map_err(|_| "its answer is not text".to_string())
}

#[cfg(test)]
#[path = "../tests/teller.rs"]
mod tests;
