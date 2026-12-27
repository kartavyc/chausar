//! Built-in starting points. Each must pass the same checks as any saved dashboard.

use crate::doc::Doc;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Template {
    pub id: String,
    pub title: String,
    pub description: String,
    pub doc: Doc,
}

fn t(id: &str, title: &str, description: &str, doc: serde_json::Value) -> Template {
    Template {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        doc: serde_json::from_value(doc).expect("templates are valid documents"),
    }
}

pub fn all() -> Vec<Template> {
    vec![
        t(
            "money",
            "Money overview",
            "What was paid and is owed this month, what was billed each month, who owes what, and spending by category.",
            json!({
                "title": "Money overview",
                "pages": [{"title": "This month", "widgets": [
                    {"kind": "goal", "title": "Money goal", "query": {"op": "money.goal", "input": {}}, "layout": {"x": 0, "y": 0, "w": 6, "h": 2}},
                    {"kind": "stat", "title": "Owed to you", "query": {"type": "invoice", "where": [{"field": "state", "op": "in", "value": ["issued", "part_paid"]}], "measures": [{"fn": "sum", "field": "balance", "as": "owed"}], "group_by": []}, "layout": {"x": 0, "y": 2, "w": 6, "h": 2}},
                    {"kind": "bar", "title": "Billed by month, before tax", "query": {"type": "invoice", "where": [{"field": "state", "op": "in", "value": ["issued", "part_paid", "paid"]}], "group_by": [{"field": "issue_date", "bucket": "month"}], "measures": [{"fn": "sum", "field": "taxable", "as": "billed"}]}, "layout": {"x": 6, "y": 0, "w": 6, "h": 4}},
                    {"kind": "table", "title": "Who owes what", "query": {"op": "money.receivables", "input": {}}, "layout": {"x": 0, "y": 4, "w": 6, "h": 4}},
                    {"kind": "bar", "title": "Spending by category", "query": {"type": "expense", "group_by": [{"field": "category"}], "measures": [{"fn": "sum", "field": "amount", "as": "spent"}]}, "layout": {"x": 6, "y": 4, "w": 6, "h": 4}}
                ]}]
            }),
        ),
        t(
            "sales",
            "Sales pipeline",
            "Open deals by stage, new leads by week, and offers waiting for an answer.",
            json!({
                "title": "Sales pipeline",
                "pages": [{"title": "Pipeline", "widgets": [
                    {"kind": "funnel", "title": "Deals by stage", "query": {"type": "opportunity", "group_by": [{"field": "state"}], "measures": [{"fn": "count", "as": "deals"}]}},
                    {"kind": "line", "title": "New leads by week", "query": {"type": "lead", "group_by": [{"field": "created_at", "bucket": "week"}], "measures": [{"fn": "count", "as": "leads"}]}},
                    {"kind": "list", "title": "Offers waiting", "query": {"type": "offer", "where": [{"field": "state", "op": "eq", "value": "sent"}], "sort": [{"field": "updated_at", "dir": "asc"}], "limit": 10}}
                ]}]
            }),
        ),
        t(
            "customers",
            "Customers",
            "Customers by status and city, newest customers, and what needs attention.",
            json!({
                "title": "Customers",
                "pages": [{"title": "Customers", "widgets": [
                    {"kind": "pie", "title": "By status", "query": {"type": "customer", "group_by": [{"field": "state"}], "measures": [{"fn": "count", "as": "customers"}]}},
                    {"kind": "bar", "title": "By city", "query": {"type": "customer", "group_by": [{"field": "city"}], "measures": [{"fn": "count", "as": "customers"}]}},
                    {"kind": "table", "title": "Newest", "query": {"type": "customer", "sort": [{"field": "created_at", "dir": "desc"}], "limit": 10}},
                    {"kind": "queue", "title": "Needs attention", "query": {"op": "insights.list", "input": {}}}
                ]}]
            }),
        ),
        t(
            "agents",
            "Agent work",
            "What agents did over the last 30 days: how their runs ended, runs by day, and by agent.",
            json!({
                "title": "Agent work",
                "pages": [{"title": "Last 30 days", "widgets": [
                    {"kind": "stat", "title": "Runs", "query": {"op": "dashboards.agent_work", "input": {"days": 30}}},
                    {"kind": "pie", "title": "How runs ended", "query": {"op": "dashboards.agent_work", "input": {"days": 30, "by": "state"}}},
                    {"kind": "line", "title": "Runs by day", "query": {"op": "dashboards.agent_work", "input": {"days": 30, "by": "day"}}},
                    {"kind": "bar", "title": "Runs by agent", "query": {"op": "dashboards.agent_work", "input": {"days": 30, "by": "agent"}}}
                ]}]
            }),
        ),
        t(
            "ai_usage",
            "AI usage",
            "Tokens and turns by day, model and agent over the last 30 days.",
            json!({
                "title": "AI usage",
                "pages": [{"title": "Last 30 days", "widgets": [
                    {"kind": "stat", "title": "Turns", "query": {"op": "dashboards.ai_usage", "input": {"days": 30}}},
                    {"kind": "line", "title": "Tokens by day", "query": {"op": "dashboards.ai_usage", "input": {"days": 30, "by": "day"}}},
                    {"kind": "bar", "title": "Tokens by model", "query": {"op": "dashboards.ai_usage", "input": {"days": 30, "by": "model"}}},
                    {"kind": "bar", "title": "Tokens by agent", "query": {"op": "dashboards.ai_usage", "input": {"days": 30, "by": "agent"}}}
                ]}]
            }),
        ),
        t(
            "margins",
            "Margins",
            "What each customer earned, what it cost and the profit, from the money records.",
            json!({
                "title": "Margins",
                "pages": [{"title": "By customer", "widgets": [
                    {"kind": "bar", "title": "Profit by customer", "query": {"op": "dashboards.margins", "input": {}}},
                    {"kind": "stat", "title": "Owed to you", "query": {"type": "invoice", "where": [{"field": "state", "op": "in", "value": ["issued", "part_paid"]}], "measures": [{"fn": "sum", "field": "balance", "as": "owed"}], "group_by": []}},
                    {"kind": "bar", "title": "Spending by category", "query": {"type": "expense", "group_by": [{"field": "category"}], "measures": [{"fn": "sum", "field": "amount", "as": "spent"}]}}
                ]}]
            }),
        ),
        t(
            "conversion",
            "Conversion",
            "How many leads were reached, qualified and became customers, and the share that became customers.",
            json!({
                "title": "Conversion",
                "pages": [{"title": "Leads", "widgets": [
                    {"kind": "stat", "title": "Leads that became customers, percent", "query": {"op": "dashboards.conversion", "input": {"show": "rate"}}},
                    {"kind": "stat", "title": "Leads", "query": {"type": "lead", "group_by": [], "measures": []}},
                    {"kind": "funnel", "title": "From lead to customer", "query": {"op": "dashboards.conversion", "input": {"show": "steps"}}},
                    {"kind": "bar", "title": "Leads by source", "query": {"type": "lead", "group_by": [{"field": "source"}], "measures": [{"fn": "count", "as": "leads"}]}}
                ]}]
            }),
        ),
        t(
            "workflows",
            "Workflow health",
            "How workflow runs ended over the last 30 days, and which workflows fail.",
            json!({
                "title": "Workflow health",
                "pages": [{"title": "Last 30 days", "widgets": [
                    {"kind": "stat", "title": "Runs", "query": {"op": "dashboards.workflow_health", "input": {"days": 30}}},
                    {"kind": "pie", "title": "How runs ended", "query": {"op": "dashboards.workflow_health", "input": {"days": 30, "by": "state"}}},
                    {"kind": "bar", "title": "Runs by workflow", "query": {"op": "dashboards.workflow_health", "input": {"days": 30, "by": "workflow"}}}
                ]}]
            }),
        ),
    ]
}
