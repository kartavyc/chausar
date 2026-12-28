WITH RECURSIVE visible AS (
  SELECT a.id, coalesce(nullif(p.mode,'inherit'),json_extract(a.profile,'$.notify'),'needs_you') AS level,
    json_extract(a.profile,'$.finish_check') AS review
  FROM agents a LEFT JOIN agent_notification_preferences p ON p.agent_id=a.id AND p.reader=?5
  WHERE a.workspace_id=?1 AND a.hidden=0 AND a.state<>'archived'
), paused AS (
  SELECT p.conversation_id FROM channel_alert_preferences p
  JOIN conversations c ON c.id=p.conversation_id AND c.workspace_id=?1
  WHERE p.reader=coalesce(?2,'owner') AND (p.paused_until=0 OR p.paused_until>?4)
), recent_roots AS (
  SELECT root_run_id AS id FROM runs WHERE workspace_id=?1 AND updated_at>=?3
  UNION
  SELECT r.root_run_id FROM tasks t JOIN runs r ON r.id=t.parent_run_id AND r.workspace_id=t.workspace_id
  WHERE t.workspace_id=?1 AND t.updated_at>=?3
), recent_groups AS (
  SELECT DISTINCT c.id AS chat, coalesce(root.channel_request_id,root.id) AS request,
    coalesce(preference.mode='finished',0) AS personal_finished
  FROM recent_roots recent JOIN runs root ON root.id=recent.id AND root.workspace_id=?1
  JOIN conversations c ON c.id=root.conversation_id AND c.workspace_id=root.workspace_id
  JOIN conversations channel ON channel.id=coalesce(c.channel_id,c.id) AND channel.workspace_id=c.workspace_id
  LEFT JOIN channel_alert_preferences preference ON preference.conversation_id=channel.id
    AND preference.reader=coalesce(?2,'owner')
  WHERE root.kind='chat' AND root.parent_run_id IS NULL AND c.kind='group'
    AND c.state<>'archived' AND channel.state<>'archived'
    AND CASE preference.mode WHEN 'quiet' THEN 0 WHEN 'finished' THEN 1 ELSE NOT channel.channel_quiet END
), family(chat,request,id) AS (
  SELECT g.chat,g.request,r.id FROM recent_groups g JOIN runs r ON r.conversation_id=g.chat
  WHERE r.workspace_id=?1 AND r.kind='chat' AND r.parent_run_id IS NULL
    AND coalesce(r.channel_request_id,r.id)=g.request
  UNION
  SELECT f.chat,f.request,r.id FROM family f JOIN runs r ON r.parent_run_id=f.id WHERE r.workspace_id=?1
  UNION
  SELECT f.chat,f.request,r.id FROM family f JOIN tasks t ON t.parent_run_id=f.id
    JOIN runs r ON r.id=t.run_id AND r.workspace_id=t.workspace_id WHERE t.workspace_id=?1
), grouped_work(chat,request,id,at,busy) AS (
  SELECT f.chat,f.request,r.id,r.updated_at,r.state IN {open}
  FROM family f JOIN runs r ON r.id=f.id
  UNION
  SELECT f.chat,f.request,t.id,t.updated_at,t.state IN ('todo','waiting','working','stuck')
  FROM family f JOIN runs r ON r.id=f.id
  JOIN tasks t ON t.parent_run_id=r.id OR t.id=r.task_id
  WHERE t.workspace_id=?1
), settled AS (
  SELECT chat,request,max(at) AS at,json_group_array(id) AS work
  FROM grouped_work GROUP BY chat,request
  HAVING max(busy)=0 AND max(at)>=?3
), channel_replies AS (
  SELECT s.chat,s.request,
    CASE WHEN ?6 AND count(*)=1 THEN max(CASE WHEN m.turn=r.turn THEN m.id END) END AS reply
  FROM settled s JOIN recent_groups g ON g.chat=s.chat AND g.request=s.request
  JOIN family f ON f.chat=s.chat AND f.request=s.request
  JOIN runs r ON r.id=f.id AND r.conversation_id=s.chat AND r.kind='chat' AND r.state='done'
  JOIN visible a ON a.id=r.agent_id
  JOIN conversations c ON c.id=s.chat
  JOIN messages m ON m.run_id=r.id AND m.agent_id=r.agent_id
  LEFT JOIN conversation_reads p ON p.conversation_id=c.id AND p.device_id=?2
  WHERE (a.level='everything' OR (g.personal_finished AND a.level='needs_you'))
    AND m.workspace_id=?1 AND m.conversation_id=s.chat AND m.state='complete' AND m.sender='agent'
    AND m.seq>CASE WHEN ?2 IS NULL THEN c.read_upto ELSE coalesce(p.read_upto,0) END
  GROUP BY s.chat,s.request
), alerts(kind,revision,conversation_id,at,review_run,skip_finished,work,reply) AS (
  -- Work needing attention stays current until resolved. Ignore timed retries and approvals.
  SELECT CASE WHEN w.kind='owner' THEN 'question' ELSE 'connection' END,
    w.id, r.conversation_id, w.created_at, NULL, 0, '[]', NULL
  FROM run_waits w JOIN runs r ON r.id=w.run_id
  JOIN visible a ON r.agent_id=a.id JOIN conversations c ON c.id=r.conversation_id
  WHERE w.workspace_id=?1 AND r.workspace_id=?1 AND c.workspace_id=?1 AND c.state<>'archived'
    AND a.level<>'nothing' AND w.state='open' AND r.state='waiting'
    AND (w.kind IN ('owner','connection') OR (w.kind='provider' AND w.until IS NULL))
  UNION ALL
  SELECT 'stuck', t.id||':'||t.attempts, NULL, t.updated_at, NULL, 0, json_array(t.id), NULL
  FROM tasks t JOIN visible a ON a.id=t.agent_id
  WHERE t.workspace_id=?1 AND t.state IN ('stuck','failed') AND a.level<>'nothing'
    AND NOT EXISTS (SELECT 1 FROM paused WHERE conversation_id=t.conversation_id)
  UNION ALL
  SELECT CASE WHEN r.state='done' THEN 'finished' ELSE 'stopped' END,
    r.id||':'||r.updated_at, r.conversation_id, r.updated_at,
    CASE WHEN a.review AND c.kind='direct' AND r.kind='chat' AND r.state='done' THEN r.id END,
    r.kind='chat' AND (channel.channel_quiet OR a.level<>'everything'), '[]',
    CASE WHEN ?6 AND r.kind='chat' AND r.state='done' THEN (
      SELECT m.id FROM messages m WHERE m.run_id=r.id AND m.turn=r.turn AND m.agent_id=r.agent_id
        AND m.workspace_id=?1 AND m.conversation_id=c.id AND m.state='complete' AND m.sender='agent'
        AND m.seq>CASE WHEN ?2 IS NULL THEN c.read_upto ELSE coalesce(p.read_upto,0) END
      ORDER BY m.seq DESC LIMIT 1
    ) END
  FROM runs r JOIN visible a ON r.agent_id=a.id JOIN conversations c ON c.id=r.conversation_id
  JOIN conversations channel ON channel.id=coalesce(c.channel_id,c.id) AND channel.workspace_id=c.workspace_id
  LEFT JOIN conversation_reads p ON p.conversation_id=c.id AND p.device_id=?2
  WHERE r.workspace_id=?1 AND c.workspace_id=?1 AND c.state<>'archived'
    AND r.updated_at>=?3 AND r.parent_run_id IS NULL AND r.kind IN ('chat','task')
    AND ((r.state IN ('failed','over_budget','blocked') AND a.level<>'nothing' AND r.task_id IS NULL)
      OR (r.state='done' AND (
        (a.level='everything' AND (r.kind='task' OR (c.kind<>'group' AND NOT channel.channel_quiet)))
        OR (r.kind='chat' AND c.kind='direct' AND a.review AND a.level<>'nothing'))
        AND (r.kind='task' OR EXISTS(
          SELECT 1 FROM messages m WHERE m.workspace_id=?1 AND m.conversation_id=c.id
            AND m.run_id=r.id AND m.state='complete' AND m.sender='agent'
            AND m.seq>CASE WHEN ?2 IS NULL THEN c.read_upto ELSE coalesce(p.read_upto,0) END))))
  UNION ALL
  SELECT 'finished', 'channel:'||s.chat||':'||s.request, s.chat, s.at, NULL, 0, s.work, m.reply
  FROM settled s JOIN channel_replies m ON m.chat=s.chat AND m.request=s.request
  WHERE NOT EXISTS (
    SELECT 1 FROM channel_route_requests pending
    WHERE pending.id=s.request AND pending.conversation_id=s.chat AND pending.workspace_id=?1 AND pending.state='pending'
  )
)
SELECT kind,revision,conversation_id,at,review_run,skip_finished,work,reply FROM alerts
WHERE NOT EXISTS (SELECT 1 FROM paused WHERE paused.conversation_id=alerts.conversation_id)
ORDER BY kind='finished',at DESC,revision DESC
