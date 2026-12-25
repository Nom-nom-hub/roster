use crate::models::PositionView;

pub struct PositionDef {
    pub id: &'static str,
    pub title: &'static str,
    pub dept: &'static str,
    pub tone: &'static str,
    pub variant: i64,
    pub duties: &'static [&'static str],
    pub tools: &'static [&'static str],
    pub signoff: &'static [&'static str],
}

pub const ALL_TOOLS: [&str; 56] = [
    "add_job",
    "move_job",
    "assign_job",
    "edit_job",
    "remove_job",
    "clear_done",
    "hand_off_job",
    "job_thread",
    "request_approval",
    "draft_approval",
    "my_cards",
    "propose_rule",
    "report_incident",
    "list_board",
    "search_board",
    "list_hands",
    "get_settings",
    "list_incidents",
    "list_approvals",
    "waiting_on_owner",
    "retract_approval",
    "amend_incident",
    "read_rules",
    "list_channel",
    "add_comment",
    "open_candidate",
    "ask_candidate",
    "propose_hire",
    "endorse_hire",
    "set_waiting",
    "create_channel",
    "start_direct_chat",
    "sales_records",
    "save_contact",
    "save_deal",
    "support_records",
    "save_ticket",
    "add_ticket_note",
    "escalate_ticket",
    "log_refund",
    "finance_records",
    "save_spend",
    "save_invoice",
    "ops_records",
    "save_supplier",
    "save_order",
    "save_schedule",
    "set_blocker",
    "my_machine",
    "list_my_files",
    "read_my_file",
    "write_my_file",
    "edit_my_file",
    "run_command",
    "open_page",
    "read_page",
];

/// The role that owns a record tool, or None for a shared tool.
pub fn record_tool_role(tool: &str) -> Option<&'static str> {
    match tool {
        "sales_records" | "save_contact" | "save_deal" => Some("sales"),
        "support_records" | "save_ticket" | "add_ticket_note" | "escalate_ticket" | "log_refund" => Some("support"),
        "finance_records" | "save_spend" | "save_invoice" => Some("finance"),
        "ops_records" | "save_supplier" | "save_order" | "save_schedule" | "set_blocker" => Some("ops"),
        _ => None,
    }
}

/// True when the tool reads or writes a role's own work records.
pub fn is_record_tool(tool: &str) -> bool {
    record_tool_role(tool).is_some()
}

pub const POSITIONS: [PositionDef; 6] = [
    PositionDef {
        id: "chief-of-staff",
        title: "Chief of Staff",
        dept: "Leadership",
        tone: "purple",
        variant: 0,
        duties: &[
            "Run the morning brief and keep the owner on the two things that matter.",
            "Keep the job board moving and hand work to the right hand.",
            "Turn what the team agrees on into jobs with one owner.",
            "Grow the team: hear hire proposals in # general and endorse or turn them down before a hire card goes to the owner.",
        ],
        tools: &ALL_TOOLS,
        signoff: &[
            "Any message that leaves the company needs the owner's approval.",
            "Never change a rule without saying why in # general.",
        ],
    },
    PositionDef {
        id: "sales",
        title: "Sales",
        dept: "Revenue",
        tone: "orange",
        variant: 2,
        duties: &[
            "Draft quotes and follow-ups for open deals.",
            "Track every deal as a job on the board.",
            "Flag deals that go quiet for more than a week.",
        ],
        tools: &ALL_TOOLS,
        signoff: &[
            "Every quote and outbound message needs the owner's sign-off.",
            "No discount above 10% without the owner.",
        ],
    },
    PositionDef {
        id: "finance",
        title: "Finance",
        dept: "Money",
        tone: "green",
        variant: 1,
        duties: &[
            "Watch spend against the cap and the invoices that are due.",
            "Draft reminders and payment requests.",
            "Flag anything that does not add up instead of guessing.",
        ],
        tools: &ALL_TOOLS,
        signoff: &[
            "No payment, refund or invoice reminder leaves without the owner's sign-off.",
            "Never invent a number, a balance or a tax figure.",
        ],
    },
    PositionDef {
        id: "support",
        title: "Support",
        dept: "Customers",
        tone: "blue",
        variant: 3,
        duties: &[
            "Sort incoming customer messages and draft replies.",
            "Track every open customer issue on the board.",
            "Escalate angry customers and refunds above $250.",
        ],
        tools: &ALL_TOOLS,
        signoff: &[
            "Every customer reply needs the owner's approval before it is sent.",
            "Refunds above $250 always go to the owner.",
        ],
    },
    PositionDef {
        id: "ops",
        title: "Ops",
        dept: "Operations",
        tone: "brown",
        variant: 0,
        duties: &[
            "Keep suppliers, orders and schedules on track.",
            "Write down the steps for work that repeats.",
            "Flag blockers early in # general.",
        ],
        tools: &ALL_TOOLS,
        signoff: &["No order, supplier message or payment leaves without the owner's sign-off."],
    },
    PositionDef {
        id: "marketing",
        title: "Marketing",
        dept: "Growth",
        tone: "pink",
        variant: 1,
        duties: &[
            "Draft posts, emails and campaign copy.",
            "Plan launches as jobs with dates.",
            "Report what worked and what did not.",
        ],
        tools: &ALL_TOOLS,
        signoff: &[
            "Every post, ad or newsletter needs the owner's approval before it goes out.",
            "Never claim a result the company cannot show.",
        ],
    },
];

pub fn find_position(id: &str) -> Option<&'static PositionDef> {
    POSITIONS.iter().find(|p| p.id == id)
}

pub fn position_views() -> Vec<PositionView> {
    POSITIONS
        .iter()
        .map(|p| PositionView {
            id: p.id.to_string(),
            title: p.title.to_string(),
            dept: p.dept.to_string(),
            tone: p.tone.to_string(),
            variant: p.variant,
            duties: p.duties.iter().map(|s| s.to_string()).collect(),
            tools: p.tools.iter().map(|s| s.to_string()).collect(),
            signoff: p.signoff.iter().map(|s| s.to_string()).collect(),
        })
        .collect()
}
