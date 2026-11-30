use super::*;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PullInboxGroup {
    NeedsReview,
    ChangesRequested,
    Approved,
    Draft,
    OtherOpen,
}

impl PullInboxGroup {
    fn classify(draft: Option<bool>, requested: Option<bool>, decision: Option<&str>) -> Self {
        if draft == Some(true) {
            return Self::Draft;
        }
        match decision {
            Some("CHANGES_REQUESTED") => Self::ChangesRequested,
            Some("REVIEW_REQUIRED") => Self::NeedsReview,
            _ if requested == Some(true) => Self::NeedsReview,
            Some("APPROVED") => Self::Approved,
            _ => Self::OtherOpen,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullInboxRow {
    pub row: BrowseRow,
    pub group: PullInboxGroup,
}

impl Store {
    /// Read the open PRs known locally for the account's monitored repositories.
    pub fn pull_inbox(&self, account: AccountId) -> Result<Vec<PullInboxRow>> {
        self.read(|db| {
            // Start with open PR IDs in each monitored repository before reading their summaries.
            let sql = format!(
                "SELECT {ROW_FIELDS},
                    coalesce(CASE WHEN p.updated_at IS NULL OR s.updated_at=p.updated_at THEN s.draft END,
                             json_extract(p.header,'$.draft')),
                    coalesce(CASE WHEN p.updated_at IS NULL OR s.updated_at=p.updated_at THEN s.review_requested END,
                             CASE WHEN json_type(p.header,'$.requested_reviewers')='array'
                                  THEN json_array_length(p.header,'$.requested_reviewers')>0 END,
                             (SELECT EXISTS(SELECT 1 FROM reader_facet_values reviewers
                                  WHERE reviewers.item_id=facet.item_id AND reviewers.category=facet.category)
                              FROM reader_facets facet WHERE facet.item_id=v.id AND facet.category='reviewer'
                                  AND facet.observed_at>=coalesce(v.updated_at,facet.observed_at)
                                  AND facet.observed_at>=coalesce(s.updated_at,facet.observed_at)
                                  AND facet.observed_at>=coalesce(p.updated_at,facet.observed_at))),
                    coalesce(CASE WHEN p.updated_at IS NULL OR s.updated_at=p.updated_at THEN s.review_decision END,
                             json_extract(p.header,'$.review_decision'))
                 FROM github_repository_access a JOIN items open INDEXED BY items_open_pull_inbox
                    ON open.account_id=a.account_id AND open.repository_id=a.repository_id
                    AND open.kind='pull_request' AND open.closed=0
                 CROSS JOIN reader_rows v ON v.id=open.id
                 LEFT JOIN pull_inbox_state s ON s.item_id=v.id AND s.updated_at>=coalesce(v.updated_at,s.updated_at)
                 LEFT JOIN cached_resources inventory ON inventory.repository_id=v.repository_id
                    AND inventory.family='repository-items' AND inventory.coverage=2 AND inventory.fetch=0
                 LEFT JOIN pr_revisions p ON p.id=(
                    SELECT id FROM pr_revisions WHERE account_id=v.account_id AND item_id=v.id
                    AND repository_id=v.repository_id AND updated_at>=coalesce(v.updated_at,updated_at)
                    AND updated_at>=coalesce(s.updated_at,updated_at)
                    ORDER BY updated_at DESC,id LIMIT 1)
                 WHERE a.account_id=? AND a.selected=1 AND coalesce(v.merged,0)=0
                    AND (inventory.id IS NULL OR s.observed_at>inventory.last_validation_at_ms
                         OR EXISTS(SELECT 1 FROM cached_resource_records listed
                             WHERE listed.resource_id=inventory.id AND listed.record_key=cast(v.id AS TEXT)))
                 ORDER BY v.updated_at DESC,v.owner,v.name,v.number"
            );
            let mut statement = db.prepare_cached(&sql)?;
            let mut rows = statement.query_map([account], |r| {
                let decision: Option<String> = r.get(12)?;
                Ok(PullInboxRow {
                    row: row_at(r, 0)?,
                    group: PullInboxGroup::classify(r.get(10)?, r.get(11)?, decision.as_deref()),
                })
            })?.collect::<rusqlite::Result<Vec<_>>>()?;
            rows.sort_by_key(|r| r.group);
            Ok(rows)
        })
    }
}
