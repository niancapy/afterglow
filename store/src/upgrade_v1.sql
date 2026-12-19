INSERT INTO draft.works(work_id,category,title,creation_request_id,created_at_ms,archived_at_ms)
SELECT work_id,category,title,creation_request_id,created_at_ms,archived_at_ms FROM main.works;

INSERT INTO draft.rounds SELECT * FROM main.rounds;

INSERT INTO draft.events(event_id,work_id,round_id,replaced_round_id,event_order,kind,time_precision,
    occurred_at_ms,occurred_on,submitted_at_ms,position_scaled,note_text,completion_kind)
SELECT event_id,work_id,round_id,replaced_round_id,event_order,kind,time_precision,
    occurred_at_ms,occurred_on,submitted_at_ms,position_scaled,note_text,CASE WHEN kind='finish' THEN 'manual' END
FROM main.events;
