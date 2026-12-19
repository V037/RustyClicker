//! Runs a [`Program`] as an engine [`Job`]: it gets the same stop, corner fail-safe,
//! click statistics and error reporting as the built-in clickers.

use super::model::{Condition, Node, Program};
use crate::core::CoreError;
use crate::engine::{Job, JobContext, JobKind, Step};
use crate::input::{ClickButton, ClickType};
use crate::matching::{PreparedTemplate, SCAN_INTERVAL};
use std::time::{Duration, Instant};

pub struct LogicJob {
    program: Program,
    /// Template per image slot; index = slot - 1.
    templates: Vec<Option<PreparedTemplate>>,
    button: ClickButton,
    match_threads: usize,
    frame: Vec<u8>,
}

impl LogicJob {
    /// `templates[slot - 1]` must hold the image of every slot the program uses
    /// (check with [`Program::validate`] first; a missing one ends the run with an error).
    pub fn new(
        program: Program,
        templates: Vec<Option<PreparedTemplate>>,
        button: ClickButton,
        match_threads: usize,
    ) -> Self {
        Self {
            program,
            templates,
            button,
            match_threads,
            frame: Vec::new(),
        }
    }

    /// Runs `nodes` in order; stops at the first failure.
    fn run_all(&mut self, nodes: &[Node], ctx: &mut JobContext<'_>) -> Step<bool> {
        for node in nodes {
            if !self.run_node(node, ctx)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn run_node(&mut self, node: &Node, ctx: &mut JobContext<'_>) -> Step<bool> {
        ctx.checkpoint()?;
        match node {
            Node::Sequence { children, .. } => self.run_all(children, ctx),
            Node::Repeat { times, children } => {
                let mut pass = 0u32;
                while *times == 0 || pass < *times {
                    self.run_all(children, ctx)?;
                    pass = pass.saturating_add(1);
                    // Keeps an empty or instant loop stoppable (validation rejects
                    // endless ones that never pause).
                    ctx.checkpoint()?;
                }
                Ok(true)
            }
            Node::IfElse {
                condition,
                then_branch,
                else_branch,
            } => {
                ctx.set_activity(&format!("Checking: {}", condition.label()));
                let Condition::ImageVisible { slot, confidence } = condition;
                let holds = self.find(*slot, *confidence, ctx)?.is_some();
                self.run_all(if holds { then_branch } else { else_branch }, ctx)
            }
            Node::ClickImage {
                slot,
                confidence,
                delay_ms,
                timeout_ms,
            } => {
                ctx.set_activity(&format!("Looking for slot {slot}"));
                let started = Instant::now();
                let timeout = (*timeout_ms > 0).then(|| Duration::from_millis(*timeout_ms));
                loop {
                    let scan_started = Instant::now();
                    if let Some(at) = self.find(*slot, *confidence, ctx)? {
                        ctx.set_activity(&format!("Clicked slot {slot}"));
                        ctx.click(Some(at), self.button, ClickType::Single)?;
                        ctx.sleep(Duration::from_millis(*delay_ms))?;
                        return Ok(true);
                    }
                    if timeout.is_some_and(|timeout| started.elapsed() >= timeout) {
                        return Ok(false);
                    }
                    // Idle rescans: aim for SCAN_INTERVAL between scan starts.
                    let mut pause = SCAN_INTERVAL
                        .saturating_sub(scan_started.elapsed())
                        .max(Duration::from_millis(5));
                    if let Some(timeout) = timeout {
                        pause = pause.min(timeout.saturating_sub(started.elapsed()));
                    }
                    ctx.sleep(pause)?;
                }
            }
            Node::Wait { ms } => {
                ctx.set_activity(&format!("Waiting {ms} ms"));
                ctx.sleep(Duration::from_millis(*ms))?;
                Ok(true)
            }
        }
    }

    /// Scans the screen once for the image in `slot`; returns its center in desktop
    /// coordinates.
    fn find(
        &mut self,
        slot: usize,
        confidence: f32,
        ctx: &mut JobContext<'_>,
    ) -> Step<Option<(i32, i32)>> {
        let Some(template) = slot
            .checked_sub(1)
            .and_then(|index| self.templates.get(index))
            .and_then(Option::as_ref)
        else {
            return Err(
                CoreError::TemplateCreation(format!("image slot {slot} has no image")).into(),
            );
        };
        ctx.checkpoint()?;
        let scan_started = Instant::now();
        let info = ctx.capture_gray(&mut self.frame)?;
        let found = template.find_match_detailed(
            &self.frame,
            info.width,
            info.height,
            confidence,
            Some(ctx.stop_flag()),
            self.match_threads,
        )?;
        ctx.record_scan(scan_started.elapsed());
        Ok(found.map(|hit| {
            (
                info.origin_x + hit.center_x() as i32,
                info.origin_y + hit.center_y() as i32,
            )
        }))
    }
}

impl Job for LogicJob {
    fn kind(&self) -> JobKind {
        JobKind::Logic
    }

    fn run(&mut self, ctx: &mut JobContext<'_>) -> Step {
        let root = self.program.root.clone();
        self.run_node(&root, ctx)?;
        Ok(())
    }
}
