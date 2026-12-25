PRAGMA user_version = 12;
BEGIN TRANSACTION;
CREATE TABLE allowed_sites (
            host TEXT PRIMARY KEY,
            added_at INTEGER NOT NULL
        );
CREATE TABLE approval_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            actor TEXT NOT NULL,
            action TEXT NOT NULL,
            approval_id INTEGER,
            detail TEXT NOT NULL
        );
CREATE TABLE approvals (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER,
            hand_name TEXT NOT NULL,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            recipient TEXT,
            content TEXT NOT NULL,
            status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'discarded')),
            created_at INTEGER NOT NULL,
            decided_at INTEGER,
            decided_by TEXT,
            hire_json TEXT NOT NULL DEFAULT '',
            channel_json TEXT NOT NULL DEFAULT '',
            job_id INTEGER,
            job_title TEXT NOT NULL DEFAULT '',
            chat_channel TEXT NOT NULL DEFAULT '',
            facts_json TEXT NOT NULL DEFAULT '[]',
            original_content TEXT NOT NULL DEFAULT '',
            done_at INTEGER,
            pre_decision_log_id INTEGER NOT NULL DEFAULT 0,
            pre_decision_audit_id INTEGER NOT NULL DEFAULT 0,
            decision_audit_to INTEGER NOT NULL DEFAULT 0,
            result_ref TEXT NOT NULL DEFAULT ''
        );
CREATE TABLE audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            actor TEXT NOT NULL,
            hand_id INTEGER,
            kind TEXT NOT NULL,
            action TEXT NOT NULL,
            summary TEXT NOT NULL,
            ref_kind TEXT NOT NULL DEFAULT '',
            ref_id TEXT NOT NULL DEFAULT ''
        );
CREATE TABLE candidates (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            position TEXT NOT NULL,
            reason TEXT NOT NULL DEFAULT '',
            profile TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            interview TEXT NOT NULL DEFAULT '[]',
            hired INTEGER NOT NULL DEFAULT 0,
            stage TEXT NOT NULL DEFAULT 'open',
            proposed_by TEXT NOT NULL DEFAULT '',
            proposed_name TEXT NOT NULL DEFAULT '',
            proposed_why TEXT NOT NULL DEFAULT '',
            role_json TEXT NOT NULL DEFAULT ''
        );
CREATE TABLE channels (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'channel',
            hand_ids TEXT NOT NULL DEFAULT '[]',
            position INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
INSERT INTO "channels" VALUES('general','general','channel','[]',0,1766500000000);
CREATE TABLE finance_invoices (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            number TEXT NOT NULL,
            client TEXT NOT NULL,
            amount REAL NOT NULL,
            status TEXT NOT NULL DEFAULT 'unpaid' CHECK (status IN ('unpaid', 'paid', 'overdue')),
            due_date TEXT NOT NULL DEFAULT '',
            actor TEXT NOT NULL,
            hand_id INTEGER,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE TABLE finance_spend (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            vendor TEXT NOT NULL,
            amount REAL NOT NULL,
            date TEXT NOT NULL,
            category TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            actor TEXT NOT NULL,
            hand_id INTEGER,
            created_at INTEGER NOT NULL
        );
CREATE TABLE hands (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            position TEXT NOT NULL,
            title TEXT NOT NULL,
            dept TEXT NOT NULL DEFAULT '',
            tone TEXT NOT NULL,
            variant INTEGER NOT NULL,
            duties TEXT NOT NULL,
            tools TEXT NOT NULL,
            signoff TEXT NOT NULL,
            model TEXT NOT NULL DEFAULT '',
            hired_at INTEGER NOT NULL,
            hired_by TEXT NOT NULL DEFAULT ''
        );
INSERT INTO "hands" VALUES(1,'Maya Chen','chief-of-staff','Chief of Staff','Leadership','purple',0,'["Keep the board moving."]','[]','[]','',1766500000000,'');
INSERT INTO "hands" VALUES(2,'Jon Bell','designer','Product Designer','Design','pink',1,'["Design the brand work."]','[]','[]','',1766500000000,'Maya Chen');
CREATE TABLE incidents (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            rule_id INTEGER,
            rule_text TEXT NOT NULL,
            hand_name TEXT NOT NULL,
            detail TEXT NOT NULL,
            at INTEGER NOT NULL,
            amended INTEGER NOT NULL DEFAULT 0,
            original_detail TEXT NOT NULL DEFAULT ''
        );
CREATE TABLE job_comments (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            job_id INTEGER NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
CREATE TABLE job_schedules (
            job_id INTEGER PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
            playbook_id INTEGER NOT NULL,
            kind TEXT NOT NULL,
            every_hours INTEGER NOT NULL DEFAULT 24,
            at_time TEXT NOT NULL DEFAULT '09:00',
            tz_offset_min INTEGER NOT NULL DEFAULT 0,
            next_run_at INTEGER NOT NULL,
            last_run_at INTEGER,
            last_status TEXT NOT NULL DEFAULT '',
            last_result TEXT NOT NULL DEFAULT '',
            last_step TEXT NOT NULL DEFAULT ''
        );
CREATE TABLE jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL CHECK (status IN ('backlog', 'open', 'doing', 'waiting', 'done')),
            owner_id INTEGER NOT NULL REFERENCES hands(id),
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            due_date TEXT NOT NULL DEFAULT '',
            archived INTEGER NOT NULL DEFAULT 0,
            archive_reason TEXT NOT NULL DEFAULT '',
            waiting_on TEXT NOT NULL DEFAULT ''
        );
INSERT INTO "jobs" VALUES(1,'Sort this week''s client briefs','From the old version.','open',1,1766500000000,1766500000000,'2026-01-05',0,'','');
INSERT INTO "jobs" VALUES(2,'Sketch three logo options','Keep the old data.','doing',2,1766500000000,1766500000000,'',0,'','');
CREATE TABLE machines (
            hand_id INTEGER PRIMARY KEY,
            folder TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1
        );
CREATE TABLE messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            channel TEXT NOT NULL,
            role TEXT NOT NULL,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            tools_json TEXT NOT NULL DEFAULT '',
            handled INTEGER NOT NULL DEFAULT 0
        );
INSERT INTO "messages" VALUES(1,'general','user','Alex Rivera',NULL,'Hello team, what is open?',1766500000000,'',0);
INSERT INTO "messages" VALUES(2,'general','hand','Maya Chen',1,'Two jobs are open on the board.',1766500000000,'',0);
CREATE TABLE meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
INSERT INTO "meta" VALUES('name','Old Town Studio');
INSERT INTO "meta" VALUES('does','We design brands for small shops.');
INSERT INTO "meta" VALUES('off_plate','Invoices and follow-ups');
INSERT INTO "meta" VALUES('created_at','1766500000000');
INSERT INTO "meta" VALUES('owner_name','Alex Rivera');
CREATE TABLE notifications (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL,
            kind TEXT NOT NULL,
            target_id INTEGER NOT NULL,
            line TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            read INTEGER NOT NULL DEFAULT 0
        );
CREATE TABLE ops_orders (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            supplier TEXT NOT NULL,
            item TEXT NOT NULL,
            expected_date TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned', 'ordered', 'shipped', 'received', 'cancelled')),
            note TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE TABLE ops_schedules (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            date TEXT NOT NULL,
            time TEXT NOT NULL DEFAULT '',
            owner TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE TABLE ops_suppliers (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            contact TEXT NOT NULL DEFAULT '',
            terms TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE TABLE owner_asks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL,
            ask_key TEXT NOT NULL,
            line TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            UNIQUE(hand_id, ask_key)
        );
CREATE TABLE playbook_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playbook_id INTEGER NOT NULL,
            hand_id INTEGER NOT NULL,
            job_id INTEGER,
            playbook_name TEXT NOT NULL,
            status TEXT NOT NULL,
            current_step INTEGER NOT NULL DEFAULT 0,
            total_steps INTEGER NOT NULL DEFAULT 0,
            current_url TEXT NOT NULL DEFAULT '',
            result TEXT NOT NULL DEFAULT '',
            failed_step TEXT NOT NULL DEFAULT '',
            needs_allow_host TEXT,
            late INTEGER NOT NULL DEFAULT 0,
            trigger_kind TEXT NOT NULL DEFAULT 'manual',
            approval_id INTEGER,
            started_at INTEGER NOT NULL,
            finished_at INTEGER,
            steps_json TEXT NOT NULL DEFAULT '[]'
        );
CREATE TABLE playbooks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hand_id INTEGER NOT NULL REFERENCES hands(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            steps_json TEXT NOT NULL DEFAULT '[]',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE TABLE rules (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            text TEXT NOT NULL,
            source TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
INSERT INTO "rules" VALUES(1,'Nothing leaves Roster without the owner''s approval.','Starter',1766500000000);
INSERT INTO "rules" VALUES(2,'Every job on the board has exactly one owner.','Starter',1766500000000);
CREATE TABLE sales_contacts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            company TEXT NOT NULL DEFAULT '',
            email TEXT NOT NULL DEFAULT '',
            phone TEXT NOT NULL DEFAULT '',
            last_contact TEXT NOT NULL DEFAULT '',
            next_follow_up TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE TABLE sales_deals (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            contact_id INTEGER NOT NULL REFERENCES sales_contacts(id),
            stage TEXT NOT NULL DEFAULT 'new' CHECK (stage IN ('new', 'talking', 'quoted', 'won', 'lost')),
            value REAL NOT NULL DEFAULT 0,
            next_follow_up TEXT NOT NULL DEFAULT '',
            quote TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE TABLE settings (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            base_url TEXT NOT NULL,
            model TEXT NOT NULL,
            api_key TEXT NOT NULL,
            spend_cap_usd REAL NOT NULL,
            spent_usd REAL NOT NULL,
            price_in_per_mtok REAL NOT NULL,
            price_out_per_mtok REAL NOT NULL
        );
INSERT INTO "settings" VALUES(1,'https://api.openai.com/v1','gpt-4o-mini','sk-old-company',5.0,0.25,0.15,0.6);
CREATE TABLE support_notes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ticket_id INTEGER NOT NULL REFERENCES support_tickets(id) ON DELETE CASCADE,
            author TEXT NOT NULL,
            hand_id INTEGER,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
CREATE TABLE support_refunds (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ticket_id INTEGER NOT NULL REFERENCES support_tickets(id),
            amount REAL NOT NULL,
            note TEXT NOT NULL DEFAULT '',
            actor TEXT NOT NULL,
            hand_id INTEGER,
            created_at INTEGER NOT NULL
        );
CREATE TABLE support_tickets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            subject TEXT NOT NULL,
            requester TEXT NOT NULL DEFAULT '',
            opened_date TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'waiting', 'solved')),
            escalated INTEGER NOT NULL DEFAULT 0,
            escalation_approval_id INTEGER,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
CREATE INDEX idx_audit_log_at ON audit_log(at, id);
CREATE INDEX idx_notifications_hand ON notifications(hand_id, read, id);
CREATE INDEX idx_job_comments_job ON job_comments(job_id, id);
CREATE INDEX idx_messages_channel ON messages(channel, id);
CREATE INDEX idx_support_notes_ticket ON support_notes(ticket_id, id);
CREATE INDEX idx_playbooks_hand ON playbooks(hand_id, id);
CREATE INDEX idx_playbook_runs_hand ON playbook_runs(hand_id, id);
DELETE FROM "sqlite_sequence";
INSERT INTO "sqlite_sequence" VALUES('rules',2);
INSERT INTO "sqlite_sequence" VALUES('hands',2);
INSERT INTO "sqlite_sequence" VALUES('jobs',2);
INSERT INTO "sqlite_sequence" VALUES('messages',2);
COMMIT;
