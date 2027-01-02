use super::{unavailable, uuid};
use crate::domain::{input, Facts};
use keepdeck_discussions_api::{
    Draft, Failure, InputAnswer, InputRequest, Presentation, Reply, Target,
};
use rusqlite::{params, Transaction};

pub(super) fn install(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    // A restart invalidates in-flight writers. Keep one current token per
    // checkout and author for this connection, with no row per discarded input.
    tx.execute_batch(
        "CREATE TEMP TABLE input_session (revision TEXT NOT NULL) STRICT;
         CREATE TEMP TABLE input_revisions (
             workspace TEXT NOT NULL, source TEXT NOT NULL, author TEXT NOT NULL,
             revision TEXT NOT NULL, PRIMARY KEY (workspace, source, author)
         ) STRICT;",
    )?;
    tx.execute("INSERT INTO input_session VALUES (?1)", [uuid()])?;
    Ok(())
}

pub(super) struct Scope<'a> {
    pub workspace: &'a str,
    pub source: &'a str,
    pub author: &'a str,
}

impl Scope<'_> {
    fn revision(&self, tx: &Transaction<'_>) -> Result<String, Failure> {
        tx.query_row(
            "SELECT coalesce((SELECT revision FROM input_revisions
                   WHERE workspace=?1 AND source=?2 AND author=?3), revision)
             FROM input_session",
            params![self.workspace, self.source, self.author],
            |row| row.get(0),
        )
        .map_err(unavailable)
    }

    fn advance(&self, tx: &Transaction<'_>) -> Result<String, Failure> {
        let revision = uuid();
        tx.execute(
            "INSERT INTO input_revisions VALUES (?1,?2,?3,?4)
             ON CONFLICT(workspace,source,author) DO UPDATE SET revision=excluded.revision",
            params![self.workspace, self.source, self.author, revision],
        )
        .map_err(unavailable)?;
        Ok(revision)
    }

    /// Drop the editors of a comment that is deleted. One of them may be on its
    /// way to another place without its comment, so an earlier list of them
    /// gives no right to write.
    pub(super) fn forget(&self, tx: &Transaction<'_>, message: &str) -> Result<(), Failure> {
        let dropped = tx
            .execute(
                "DELETE FROM review_inputs WHERE workspace=?1 AND source=?2 AND author=?3 AND message=?4",
                params![self.workspace, self.source, self.author, message],
            )
            .map_err(unavailable)?;
        if dropped > 0 {
            self.advance(tx)?;
        }
        Ok(())
    }

    pub(super) fn inspect(
        &self,
        tx: &Transaction<'_>,
        request: &InputRequest,
    ) -> Result<Facts, Failure> {
        let revision = self.revision(tx)?;
        let (id, saving) = match request {
            InputRequest::PrivateInputs => {
                let mut query = tx.prepare(
                    "SELECT payload FROM review_inputs WHERE workspace=?1 AND source=?2 AND author=?3
                     ORDER BY rowid",
                ).map_err(unavailable)?;
                let items = query
                    .query_map(params![self.workspace, self.source, self.author], |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(unavailable)?
                    .map(|row| {
                        serde_json::from_str(&row.map_err(unavailable)?).map_err(unavailable)
                    })
                    .collect::<Result<_, _>>()?;
                return Ok(Facts::Input(input::Observed::Inputs { revision, items }));
            }
            InputRequest::RememberInput { input, .. } => (&input.id, true),
            InputRequest::DiscardInput { id, .. } => (id, false),
        };
        let (count, existing) = tx
            .query_row(
                "SELECT count(*), coalesce(max(id=?4),0) FROM review_inputs
             WHERE workspace=?1 AND source=?2 AND author=?3",
                params![self.workspace, self.source, self.author, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(unavailable)?;
        let promoted = saving
            && tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM revisions v JOIN messages m ON m.id=v.message
                            JOIN reviews r ON r.uid=m.review
             WHERE v.request_key=?4 AND r.workspace=?1 AND r.source=?2 AND m.author=?3)",
                    params![
                        self.workspace,
                        self.source,
                        self.author,
                        format!("{}{id}", input::SAVE_PREFIX)
                    ],
                    |row| row.get(0),
                )
                .map_err(unavailable)?;
        let discarded = match request {
            InputRequest::RememberInput { input, .. } => input
                .edit
                .as_ref()
                .map(|edit| {
                    tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM messages m JOIN reviews r ON r.uid=m.review
                      WHERE r.workspace=?1 AND r.source=?2 AND m.author=?3 AND m.review=?4
                        AND m.id=?5 AND m.discarded=1)",
                        params![
                            self.workspace,
                            self.source,
                            self.author,
                            edit.message.review_uid,
                            edit.message.message_id
                        ],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(unavailable)
                })
                .transpose()?
                .unwrap_or(false),
            _ => false,
        };
        Ok(Facts::Input(input::Observed::Mutation {
            revision,
            count,
            existing,
            saved: promoted || discarded,
        }))
    }

    pub(super) fn apply(
        &self,
        tx: &Transaction<'_>,
        request: &InputRequest,
    ) -> Result<Reply, Failure> {
        match request {
            InputRequest::RememberInput { input, .. } => {
                let payload = serde_json::to_string(input).map_err(unavailable)?;
                tx.execute(
                    "INSERT INTO review_inputs VALUES (?1,?2,?3,?4,?5,?6,?7)
                     ON CONFLICT(workspace,source,author,id) DO UPDATE SET
                       snapshot=excluded.snapshot,message=excluded.message,payload=excluded.payload",
                    params![self.workspace, self.source, self.author, input.id, input.snapshot,
                        input.edit.as_ref().map(|edit| &edit.message.message_id), payload],
                ).map_err(unavailable)?;
            }
            InputRequest::DiscardInput { id, .. } => {
                tx.execute(
                    "DELETE FROM review_inputs WHERE workspace=?1 AND source=?2 AND author=?3 AND id=?4",
                    params![self.workspace, self.source, self.author, id],
                ).map_err(unavailable)?;
            }
            InputRequest::PrivateInputs => return Err(Failure::Unavailable),
        }
        Ok(Reply::Input(InputAnswer::InputChanged {
            revision: self.advance(tx)?,
        }))
    }
}

pub(super) fn promoted(
    tx: &Transaction<'_>,
    target: &Target,
    author: &str,
    key: &str,
    draft: &Draft,
    opened: bool,
) -> Result<(), Failure> {
    let (Some(id), Presentation::Git { snapshot }) =
        (input::saved_input(key), &target.presentation)
    else {
        return Ok(());
    };
    let source = serde_json::to_string(&target.resource.source).map_err(unavailable)?;
    let scope = Scope {
        workspace: &target.resource.workspace,
        source: &source,
        author,
    };
    tx.execute(
        "DELETE FROM review_inputs WHERE workspace=?1 AND source=?2 AND author=?3 AND id=?4 AND snapshot=?5",
        params![scope.workspace, scope.source, author, id, snapshot],
    ).map_err(unavailable)?;
    if opened {
        tx.execute(
            "UPDATE review_inputs SET payload=json_set(payload,'$.round',json_object('reviewUid',?5,'number',?6))
             WHERE workspace=?1 AND source=?2 AND author=?3 AND snapshot=?4
               AND json_extract(payload,'$.round') IS NULL",
            params![scope.workspace, scope.source, author, snapshot, draft.message.review_uid, draft.round],
        ).map_err(unavailable)?;
    }
    scope.advance(tx)?;
    Ok(())
}
