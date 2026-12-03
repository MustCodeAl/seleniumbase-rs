//! Running JavaScript in the page.

use super::Cdp;
use crate::mcp::ctx::{Ctx, ToolDef};
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::tool::{Args, Effect, Output, ToolError};

pub(super) fn tools() -> Vec<ToolDef<Cdp>> {
    vec![ToolDef::new(
        "run_javascript",
        "Run JavaScript",
        "Evaluate JavaScript in the active tab and return the result. A returned promise \
         is awaited. Use the dedicated tools where one fits.",
        Effect::Mixed,
        Schema::new().required(
            "expression",
            Prop::string("Code to evaluate, such as document.title"),
        ),
        run_javascript,
    )]
}

async fn run_javascript(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let expression = args.str("expression")?;
    Ok(Output::Json(
        ctx.session()
            .await?
            .inner()
            .page
            .evaluate(expression)
            .await?,
    ))
}
