//! The tree's budgets and how a child's slice is cut from its parent's allowance.

/// Output tokens a parent keeps when it starts an agent, so it can still write its answer.
pub const TOKEN_FLOOR: u64 = 1024;

/// Limits for one tree of agents, shared by all of its members.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeLimits {
    /// Restrict repository-dependent tools for the entire tree, including descendants.
    pub restricted: bool,
    /// Model requests over all agents.
    pub max_requests: u32,
    /// Tool calls over all agents (every proposed call is charged, run or not).
    pub max_calls: u32,
    /// Output tokens over all agents; each request reserves its maximum before it is sent.
    pub max_output_tokens: u64,
    /// Agents started over the tree's life.
    pub max_spawns: u32,
    /// Nesting: 1 allows the turn's agents but no grandchildren.
    pub max_depth: u32,
    /// Agents running at once (the turn itself is not counted).
    pub max_concurrency: u32,
    /// Observations of agents that still run (`agent_status`, or an `await_agent` that timed
    /// out), over the tree's life. Awaiting an agent that has ended is free.
    pub max_polls: u32,
    /// What an agent is given unless its spawn asks for less.
    pub child_requests: u32,
    pub child_calls: u32,
    pub child_output_tokens: u64,
}

impl Default for TreeLimits {
    fn default() -> Self {
        Self {
            restricted: false,
            max_requests: 64,
            max_calls: 160,
            max_output_tokens: 200_000,
            max_spawns: 8,
            max_depth: 2,
            max_concurrency: 4,
            max_polls: 24,
            child_requests: 8,
            child_calls: 16,
            child_output_tokens: 32_000,
        }
    }
}

/// What an agent may still use. Starting an agent moves a slice from the parent to the child;
/// the child's unused part moves back when it ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowance {
    pub requests: u32,
    pub calls: u32,
    pub tokens: u64,
}

impl Allowance {
    pub fn pool(limits: &TreeLimits) -> Self {
        Self {
            requests: limits.max_requests,
            calls: limits.max_calls,
            tokens: limits.max_output_tokens,
        }
    }

    pub fn add(&mut self, other: Allowance) {
        self.requests += other.requests;
        self.calls += other.calls;
        self.tokens += other.tokens;
    }

    pub fn take(&mut self, slice: Allowance) {
        self.requests -= slice.requests;
        self.calls -= slice.calls;
        self.tokens -= slice.tokens;
    }
}

/// The slice a new agent gets from `parent`, or why there is none. The parent keeps at least
/// one request, one call and [`TOKEN_FLOOR`] tokens; a spawn can ask for less than the default,
/// never more.
pub fn slice(
    limits: &TreeLimits,
    parent: &Allowance,
    requests: Option<u32>,
    calls: Option<u32>,
) -> Result<Allowance, String> {
    let slice = Allowance {
        requests: requests
            .unwrap_or(limits.child_requests)
            .min(limits.child_requests)
            .min(parent.requests.saturating_sub(1)),
        calls: calls
            .unwrap_or(limits.child_calls)
            .min(limits.child_calls)
            .min(parent.calls.saturating_sub(1)),
        tokens: limits
            .child_output_tokens
            .min(parent.tokens.saturating_sub(TOKEN_FLOOR)),
    };
    if slice.requests == 0 || slice.calls == 0 || slice.tokens < TOKEN_FLOOR {
        return Err(format!(
            "the tree's budget cannot cover another agent (it would get {} requests, {} calls, \
             {} output tokens; the agent starting it keeps a reserve)",
            slice.requests, slice.calls, slice.tokens
        ));
    }
    Ok(slice)
}
