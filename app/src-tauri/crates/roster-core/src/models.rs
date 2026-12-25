use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Company {
    pub name: String,
    pub does: String,
    pub off_plate: String,
    pub folder: String,
    pub created_at: i64,
    /// The owner's name, typed in setup or Settings. Blank means "the owner".
    #[serde(default)]
    pub owner_name: String,
}

pub const TONES: [&str; 7] = ["brown", "orange", "red", "green", "blue", "purple", "pink"];

/// A role made by the owner or a hand: title, department, short duty list,
/// palette colour and tool set. Tool sets are always read live from the build.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct CustomRoleInput {
    pub title: String,
    #[serde(default)]
    pub dept: String,
    #[serde(default)]
    pub duties: Vec<String>,
    #[serde(default)]
    pub tone: String,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hand {
    pub id: i64,
    pub name: String,
    pub position: String,
    pub title: String,
    #[serde(default)]
    pub dept: String,
    pub tone: String,
    pub variant: i64,
    pub duties: Vec<String>,
    pub tools: Vec<String>,
    pub signoff: Vec<String>,
    /// Empty string means "use the company default model".
    pub model: String,
    pub hired_at: i64,
    /// The hand that proposed and hired this hand. Empty means the owner hired it.
    #[serde(default)]
    pub hired_by: String,
}

/// One of the six positions a hand can be hired into.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PositionView {
    pub id: String,
    pub title: String,
    pub dept: String,
    pub tone: String,
    pub variant: i64,
    pub duties: Vec<String>,
    pub tools: Vec<String>,
    pub signoff: Vec<String>,
}

/// One tool action a hand took while writing a message, shown as a small chip.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolAction {
    /// "job", "approval", "file", "page" or "note".
    pub kind: String,
    pub id: Option<i64>,
    pub label: String,
    /// Real full path of the file this action made, when it made one.
    #[serde(default)]
    pub path: Option<String>,
    /// File size in bytes, when this action made a file.
    #[serde(default)]
    pub size: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: i64,
    /// "general" or "hand-<id>".
    pub channel: String,
    /// "user" or "hand".
    pub role: String,
    pub author: String,
    pub hand_id: Option<i64>,
    pub content: String,
    pub created_at: i64,
    /// Tool chips saved with the message so they stay after the turn ends.
    #[serde(default)]
    pub tools: Vec<ToolAction>,
}

/// One chat room: a shared channel, a direct chat with one hand, or a direct
/// chat between two hands.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    /// "general", "hand-<id>", "dm-<low>-<high>" or "ch-<slug>".
    pub id: String,
    pub name: String,
    /// "channel", "direct" (owner and one hand) or "hand" (two hands).
    pub kind: String,
    #[serde(default)]
    pub hand_ids: Vec<i64>,
    pub position: i64,
    pub created_at: i64,
}

/// One line of news for a hand, shown in its next prompt under
/// "Since your last turn". Never posted as a chat message.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub id: i64,
    pub hand_id: i64,
    /// "job" or "approval".
    pub kind: String,
    pub target_id: i64,
    pub line: String,
    pub created_at: i64,
    #[serde(default)]
    pub read: bool,
}

pub const JOB_STATUSES: [&str; 5] = ["backlog", "open", "doing", "waiting", "done"];

/// One plain-word step in a playbook. The hand runs it against its browser
/// surface; `write_record` writes a real note on the linked job.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybookStep {
    #[serde(default)]
    pub id: String,
    pub title: String,
    /// open_site, fill_field, click_button, read_number or write_record.
    pub kind: String,
    /// URL for open_site, field label for fill_field, button label for
    /// click_button, what to read for read_number, record text for write_record.
    #[serde(default)]
    pub target: String,
    /// Text typed by fill_field.
    #[serde(default)]
    pub value: String,
    /// Pause the run and ask the owner before this step runs.
    #[serde(default)]
    pub ask_first: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Playbook {
    pub id: i64,
    pub hand_id: i64,
    pub name: String,
    #[serde(default)]
    pub steps: Vec<PlaybookStep>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunStep {
    pub index: i64,
    pub title: String,
    pub kind: String,
    /// pending, running, done, failed, paused, refused or stopped.
    pub status: String,
    #[serde(default)]
    pub detail: String,
    /// The page the hand was on when this step ran.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub at: i64,
    /// Relative path of the step screenshot in the hand's machine folder.
    #[serde(default)]
    pub screenshot: String,
}

/// One real playbook run. Steps and the result are stored, so the run stays
/// readable after a restart.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybookRun {
    pub id: i64,
    pub playbook_id: i64,
    pub hand_id: i64,
    pub job_id: Option<i64>,
    pub playbook_name: String,
    /// running, paused, done, failed or refused.
    pub status: String,
    pub current_step: i64,
    pub total_steps: i64,
    #[serde(default)]
    pub current_url: String,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub failed_step: String,
    #[serde(default)]
    pub needs_allow_host: Option<String>,
    #[serde(default)]
    pub late: bool,
    /// manual, schedule or catchup.
    pub trigger: String,
    #[serde(default)]
    pub approval_id: Option<i64>,
    pub started_at: i64,
    #[serde(default)]
    pub finished_at: Option<i64>,
    #[serde(default)]
    pub steps: Vec<RunStep>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AllowedSite {
    pub host: String,
    pub added_at: i64,
}

/// A repeating playbook on one job. Times are stored as epoch milliseconds in
/// UTC; the local time and time zone offset come from the window.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct JobSchedule {
    pub job_id: i64,
    pub playbook_id: i64,
    pub playbook_name: String,
    /// hours or daily.
    pub kind: String,
    pub every_hours: i64,
    /// Local HH:MM for a daily schedule.
    pub at_time: String,
    pub tz_offset_min: i64,
    pub next_run_at: i64,
    pub last_run_at: Option<i64>,
    #[serde(default)]
    pub last_status: String,
    #[serde(default)]
    pub last_result: String,
    #[serde(default)]
    pub last_step: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: i64,
    pub title: String,
    pub detail: String,
    /// One of backlog, open, doing, done.
    pub status: String,
    pub owner_id: i64,
    pub owner_name: String,
    #[serde(default)]
    pub owner_title: String,
    pub owner_tone: String,
    pub owner_variant: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// Due date as YYYY-MM-DD, or empty when none is set.
    #[serde(default)]
    pub due_date: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub archive_reason: String,
    /// Who a waiting job waits on. Empty for every other status.
    #[serde(default)]
    pub waiting_on: String,
    /// True while an unread hand notification points at this job.
    #[serde(default)]
    pub has_update: bool,
    #[serde(default)]
    pub comments: Vec<JobComment>,
    /// Real files a hand made for this job, one line per file.
    #[serde(default)]
    pub files: Vec<JobFile>,
    /// A repeating playbook run for this job, when one is set.
    #[serde(default)]
    pub schedule: Option<JobSchedule>,
}

/// One real file a hand wrote, edited or captured as a screenshot for a job.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobFile {
    pub id: i64,
    pub job_id: i64,
    pub hand_id: i64,
    pub hand_name: String,
    /// Path inside the hand's workspace, for example notes.md.
    pub name: String,
    pub size: i64,
    /// Real full path on this computer.
    pub full_path: String,
    /// wrote, edited or screenshot.
    pub action: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobComment {
    pub id: i64,
    pub job_id: i64,
    pub author: String,
    pub hand_id: Option<i64>,
    pub content: String,
    pub created_at: i64,
}

/// Fields a hand or the UI may change on a job. Missing fields stay as they are.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct JobPatch {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub owner_id: Option<i64>,
    #[serde(default)]
    pub due_date: Option<String>,
}

pub const APPROVAL_KINDS: [&str; 10] = ["email", "message", "payment", "post", "other", "hire", "channel", "rule", "spend", "playbook"];

/// One fact an approval card relies on: a name, a number, a price, a client
/// detail. A fact the hand does not have is refused before a card is raised.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CardFact {
    pub label: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: i64,
    pub hand_id: Option<i64>,
    pub hand_name: String,
    pub kind: String,
    pub title: String,
    pub recipient: Option<String>,
    /// The exact content, or the final owner-edited text once edited. Shown before any sign-off.
    pub content: String,
    /// The text before the owner edited it. Empty when the card was never edited.
    #[serde(default)]
    pub original_content: String,
    /// One of pending, approved, discarded.
    pub status: String,
    pub created_at: i64,
    pub decided_at: Option<i64>,
    pub decided_by: Option<String>,
    /// When the owner pressed Mark as done. Roster never sends anything itself.
    #[serde(default)]
    pub done_at: Option<i64>,
    /// Extra details for a hire card: the bot, its role, why and the interview.
    #[serde(default)]
    pub hire: Option<HireDraft>,
    /// Details for a channel card: the channel a hand asks to create.
    #[serde(default)]
    pub channel: Option<ChannelDraft>,
    /// The job the card belongs to, when it belongs to one.
    #[serde(default)]
    pub job_id: Option<i64>,
    #[serde(default)]
    pub job_title: String,
    /// The chat the card was raised in, for example general or hand-2.
    #[serde(default)]
    pub chat_channel: String,
    /// The facts the card uses. Any missing fact is refused before the card exists.
    #[serde(default)]
    pub facts: Vec<CardFact>,
    /// True while an unread hand notification points at this card.
    #[serde(default)]
    pub has_update: bool,
    /// The paused playbook run this card belongs to, when it is a playbook card.
    #[serde(default)]
    pub playbook_run_id: Option<i64>,
}

/// One row on the read-only Audit page: who did what, when, and the item it
/// points at (a card, a job, a chat, a rule or a channel).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    pub at: i64,
    pub actor: String,
    pub hand_id: Option<i64>,
    /// card, message, job, rule or channel.
    pub kind: String,
    /// raised, edited, approved, discarded, undone, marked_done, posted,
    /// created, moved, reassigned, archived, deleted, proposed, accepted.
    pub action: String,
    pub summary: String,
    /// card, job, chat, rule or channel.
    pub ref_kind: String,
    pub ref_id: String,
}

/// A channel a hand asks the owner to create. Nothing exists until approval.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDraft {
    pub name: String,
    #[serde(default)]
    pub purpose: String,
}

/// One interview exchange with a candidate bot.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InterviewQa {
    pub question: String,
    pub answer: String,
}

/// The details of a hire approval card. The hand is created only when the
/// owner approves the card. Edit can change the name or the position first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HireDraft {
    pub candidate_id: i64,
    pub name: String,
    pub position: String,
    pub title: String,
    pub why: String,
    pub profile: String,
    pub interview: Vec<InterviewQa>,
    /// True when the Chief of Staff endorsed this hire before the card went to the owner.
    #[serde(default)]
    pub chief_agreed: bool,
    #[serde(default)]
    pub dept: String,
    #[serde(default)]
    pub tone: String,
    #[serde(default)]
    pub variant: i64,
    #[serde(default)]
    pub duties: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub signoff: Vec<String>,
}

/// A candidate bot opened by a hand. It is not on the roster until a hire
/// card for it is approved.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: i64,
    pub position: String,
    pub title: String,
    pub reason: String,
    pub profile: String,
    pub interview: Vec<InterviewQa>,
    pub created_at: i64,
    /// "open", "awaiting_chief", "endorsed", "declined" or "hired".
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub proposed_by: String,
    #[serde(default)]
    pub proposed_name: String,
    #[serde(default)]
    pub proposed_why: String,
    #[serde(default)]
    pub dept: String,
    #[serde(default)]
    pub tone: String,
    #[serde(default)]
    pub variant: i64,
    #[serde(default)]
    pub duties: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub signoff: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: i64,
    pub at: i64,
    pub actor: String,
    /// requested, approved, edited, discarded.
    pub action: String,
    pub approval_id: Option<i64>,
    pub detail: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: i64,
    pub text: String,
    /// "Starter", "Owner" or the name of the hand that proposed it.
    pub source: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Incident {
    pub id: i64,
    pub rule_id: Option<i64>,
    pub rule_text: String,
    pub hand_name: String,
    pub detail: String,
    pub at: i64,
    #[serde(default)]
    pub amended: bool,
    #[serde(default)]
    pub original_detail: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub spend_cap_usd: f64,
    pub spent_usd: f64,
    pub price_in_per_mtok: f64,
    pub price_out_per_mtok: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
            api_key: String::new(),
            spend_cap_usd: 5.0,
            spent_usd: 0.0,
            price_in_per_mtok: 0.15,
            price_out_per_mtok: 0.60,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CompanyState {
    pub company: Company,
    pub hands: Vec<Hand>,
    pub messages: Vec<Message>,
    pub jobs: Vec<Job>,
    pub approvals: Vec<Approval>,
    pub log: Vec<LogEntry>,
    pub rules: Vec<Rule>,
    pub incidents: Vec<Incident>,
    pub settings: Settings,
    #[serde(default)]
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub archived_jobs: Vec<Job>,
    #[serde(default)]
    pub notifications: Vec<Notification>,
    #[serde(default)]
    pub audit: Vec<AuditEntry>,
    #[serde(default)]
    pub sales: SalesRecords,
    #[serde(default)]
    pub support: SupportRecords,
    #[serde(default)]
    pub finance: FinanceRecords,
    #[serde(default)]
    pub ops: OpsRecords,
    #[serde(default)]
    pub playbooks: Vec<Playbook>,
    #[serde(default)]
    pub playbook_runs: Vec<PlaybookRun>,
    #[serde(default)]
    pub allowed_sites: Vec<AllowedSite>,
    /// The org chart built from real hands and real hire history.
    #[serde(default)]
    pub org: Option<OrgChart>,
    /// One machine card per hand, read from disk.
    #[serde(default)]
    pub machines: Vec<MachineView>,
}

/* --------------------------------------------------------------- machines */

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MachineView {
    pub hand_id: i64,
    pub hand_name: String,
    /// Folder name like `acme/theo` under `<company folder>/machines`.
    pub folder_name: String,
    pub path: String,
    /// False when the hand has no machine yet.
    #[serde(default)]
    pub has_machine: bool,
    /// False when the folder is missing on disk.
    pub exists: bool,
    pub enabled: bool,
    pub files: i64,
    pub bytes: i64,
    /// Plain words for the browser state: Off, Idle, Running step X of Y…
    pub browser_state: String,
    /// Plain message when the disk could not be read.
    #[serde(default)]
    pub error: Option<String>,
    /// The real files on disk, so the machine page can list them.
    #[serde(default)]
    pub file_list: Vec<MachineFile>,
    /// Path of the newest real screenshot in this hand's folder, when one exists.
    #[serde(default)]
    pub latest_screenshot: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StartFreshResult {
    pub backup_path: String,
    pub state: CompanyState,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackupResult {
    pub path: String,
    pub changed_during_copy: bool,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub state: CompanyState,
    pub safety_backup_path: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MachineFile {
    pub name: String,
    pub size: i64,
    pub modified_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MachineInspect {
    pub machine: MachineView,
    pub files: Vec<MachineFile>,
    pub runs: Vec<PlaybookRun>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OrgRecords {
    pub jobs: i64,
    pub jobs_done: i64,
    pub comments: i64,
    pub cards: i64,
    pub messages: i64,
    pub playbooks: i64,
    pub runs: i64,
    pub audit: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OrgHand {
    pub id: i64,
    pub name: String,
    pub title: String,
    pub dept: String,
    pub tone: String,
    pub variant: i64,
    pub position: String,
    #[serde(default)]
    pub hired_by: String,
    pub joined_at: i64,
    /// "Nova joined the team, hired by Ada" or "Hired by you".
    pub joined_line: String,
    pub duties: Vec<String>,
    pub working_on: Vec<String>,
    pub machine: MachineView,
    pub records: OrgRecords,
    pub is_chief: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OrgDept {
    pub name: String,
    pub hands: Vec<OrgHand>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OrgChart {
    pub owner_name: String,
    pub company_name: String,
    pub chief: Option<OrgHand>,
    pub departments: Vec<OrgDept>,
    pub hand_count: i64,
    pub hands: Vec<OrgHand>,
}

/* ----------------------------------------------------- role work records */

pub const DEAL_STAGES: [&str; 5] = ["new", "talking", "quoted", "won", "lost"];
pub const TICKET_STATUSES: [&str; 3] = ["open", "waiting", "solved"];
pub const INVOICE_STATUSES: [&str; 3] = ["unpaid", "paid", "overdue"];
pub const ORDER_STATUSES: [&str; 5] = ["planned", "ordered", "shipped", "received", "cancelled"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SalesContact {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    /// Last contact date as YYYY-MM-DD, or empty.
    #[serde(default)]
    pub last_contact: String,
    /// Next follow-up date as YYYY-MM-DD, or empty.
    #[serde(default)]
    pub next_follow_up: String,
    #[serde(default)]
    pub notes: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SalesDeal {
    pub id: i64,
    pub title: String,
    pub contact_id: i64,
    #[serde(default)]
    pub contact_name: String,
    /// new, talking, quoted, won or lost.
    pub stage: String,
    pub value: f64,
    /// Next follow-up date as YYYY-MM-DD, or empty.
    #[serde(default)]
    pub next_follow_up: String,
    /// The quote text for this deal, or empty when no quote was made yet.
    #[serde(default)]
    pub quote: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SalesRecords {
    #[serde(default)]
    pub contacts: Vec<SalesContact>,
    #[serde(default)]
    pub deals: Vec<SalesDeal>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TicketNote {
    pub id: i64,
    pub ticket_id: i64,
    pub author: String,
    pub hand_id: Option<i64>,
    pub content: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SupportTicket {
    pub id: i64,
    pub subject: String,
    pub requester: String,
    /// Opened date as YYYY-MM-DD.
    #[serde(default)]
    pub opened_date: String,
    /// open, waiting or solved.
    pub status: String,
    #[serde(default)]
    pub escalated: bool,
    #[serde(default)]
    pub escalation_approval_id: Option<i64>,
    #[serde(default)]
    pub notes: Vec<TicketNote>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SupportRefund {
    pub id: i64,
    pub ticket_id: i64,
    pub amount: f64,
    #[serde(default)]
    pub note: String,
    pub actor: String,
    pub hand_id: Option<i64>,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SupportRecords {
    #[serde(default)]
    pub tickets: Vec<SupportTicket>,
    #[serde(default)]
    pub refunds: Vec<SupportRefund>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpendEntry {
    pub id: i64,
    pub vendor: String,
    pub amount: f64,
    /// Date as YYYY-MM-DD.
    pub date: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub note: String,
    pub actor: String,
    pub hand_id: Option<i64>,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Invoice {
    pub id: i64,
    pub number: String,
    pub client: String,
    pub amount: f64,
    /// unpaid, paid or overdue.
    pub status: String,
    #[serde(default)]
    pub due_date: String,
    pub actor: String,
    pub hand_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct FinanceRecords {
    #[serde(default)]
    pub spend: Vec<SpendEntry>,
    #[serde(default)]
    pub invoices: Vec<Invoice>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Supplier {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub contact: String,
    #[serde(default)]
    pub terms: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpsOrder {
    pub id: i64,
    pub supplier: String,
    pub item: String,
    #[serde(default)]
    pub expected_date: String,
    /// planned, ordered, shipped, received or cancelled.
    pub status: String,
    #[serde(default)]
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpsSchedule {
    pub id: i64,
    pub title: String,
    /// Date as YYYY-MM-DD.
    pub date: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpsBlocker {
    /// One line of what is blocking. Empty means nothing is blocked.
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub updated_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpsRecords {
    #[serde(default)]
    pub suppliers: Vec<Supplier>,
    #[serde(default)]
    pub orders: Vec<OpsOrder>,
    #[serde(default)]
    pub schedules: Vec<OpsSchedule>,
    #[serde(default)]
    pub blocker: OpsBlocker,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NewCompany {
    pub folder: String,
    pub name: String,
    pub does: String,
    pub off_plate: String,
    #[serde(default)]
    pub owner_name: String,
    /// Starter company id: "studio", "shop", "agency", or empty for empty.
    #[serde(default)]
    pub starter: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SettingsInput {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub spend_cap_usd: f64,
    pub price_in_per_mtok: f64,
    pub price_out_per_mtok: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    pub message: String,
    pub reply: String,
    pub model: String,
    pub latency_ms: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// "current", "available", "none" or "error".
    pub status: String,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub url: Option<String>,
    /// Release notes from the GitHub release body.
    #[serde(default)]
    pub notes: Option<String>,
    /// Download URL for the Windows setup exe in the release assets.
    #[serde(default)]
    pub setup_url: Option<String>,
    #[serde(default)]
    pub setup_name: Option<String>,
    /// SHA-256 of the setup exe, read from the release notes. The downloaded
    /// file must match it before the installer is run.
    #[serde(default)]
    pub setup_sha256: Option<String>,
    /// Download URL for the portable exe in the release assets, when present.
    #[serde(default)]
    pub portable_url: Option<String>,
    /// True when Roster is running from the portable exe, not an installed build.
    #[serde(default)]
    pub portable: bool,
    pub message: String,
}

/// Events sent from the engine to the UI while a hand answers.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChatEvent {
    #[serde(rename_all = "camelCase")]
    Message { request_id: String, message: Message },
    #[serde(rename_all = "camelCase")]
    TurnStart { request_id: String, hand_id: i64, hand_name: String },
    /// The hand is busy with an earlier turn; this message waits its turn.
    #[serde(rename_all = "camelCase")]
    Queued { request_id: String, hand_id: i64, hand_name: String },
    #[serde(rename_all = "camelCase")]
    Delta { request_id: String, hand_id: i64, text: String },
    #[serde(rename_all = "camelCase")]
    TurnEnd { request_id: String, hand_id: i64 },
    #[serde(rename_all = "camelCase")]
    StillThinking { request_id: String, hand_id: i64, hand_name: String },
    #[serde(rename_all = "camelCase")]
    Tool {
        request_id: String,
        hand_id: i64,
        hand_name: String,
        summary: String,
        label: String,
        kind: String,
        target_id: Option<i64>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        size: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    Refresh,
    #[serde(rename_all = "camelCase")]
    Stopped { request_id: String },
    #[serde(rename_all = "camelCase")]
    Error { request_id: String, message: String },
    #[serde(rename_all = "camelCase")]
    Done { request_id: String },
    /// The hand wants to open a web page that is not on the allowlist yet.
    #[serde(rename_all = "camelCase")]
    SiteRequest {
        request_id: String,
        hand_id: i64,
        hand_name: String,
        host: String,
        url: String,
        channel: String,
    },
}
