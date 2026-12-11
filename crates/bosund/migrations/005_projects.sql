-- M10: projects are first-class. Each has settings of its own and exactly one bot, its project
-- manager.
ALTER TABLE projects ADD COLUMN colour TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN icon TEXT NOT NULL DEFAULT 'folder-git-2';
ALTER TABLE projects ADD COLUMN default_branch TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN worktree_root TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN setup_script TEXT NOT NULL DEFAULT '';
ALTER TABLE projects ADD COLUMN run_commands TEXT NOT NULL DEFAULT '[]';
ALTER TABLE projects ADD COLUMN env_files TEXT NOT NULL DEFAULT '[]';
-- 1: the manager's workers stay inside the project.
ALTER TABLE projects ADD COLUMN fence INTEGER NOT NULL DEFAULT 1;

-- Several bots on one project: the oldest stays as its manager, the others become personal bots.
-- The daemon reads these notes once, copies each moved bot's memory out of the repo and says what
-- happened in its log.
INSERT INTO kv (key, value)
  SELECT 'm10_moved:' || b.id, b.project_id FROM bots b
  WHERE b.project_id IS NOT NULL AND EXISTS (
    SELECT 1 FROM bots o WHERE o.project_id = b.project_id
      AND (o.created_at < b.created_at OR (o.created_at = b.created_at AND o.rowid < b.rowid)));
UPDATE bots SET project_id = NULL WHERE id IN (SELECT substr(key, 11) FROM kv WHERE key LIKE 'm10_moved:%');
UPDATE bots SET kind = 'project' WHERE project_id IS NOT NULL;
UPDATE bots SET kind = 'personal' WHERE project_id IS NULL AND kind IN ('project', 'group-member');
-- The fence was a switch per bot; it is the project's now.
UPDATE projects SET fence = 0 WHERE id IN (
  SELECT b.project_id FROM bots b JOIN kv ON kv.key = 'fence_open:' || b.id AND kv.value = '1'
  WHERE b.project_id IS NOT NULL);
UPDATE projects SET colour = COALESCE((SELECT colour FROM bots WHERE bots.project_id = projects.id), '');
CREATE UNIQUE INDEX bots_one_per_project ON bots (project_id) WHERE project_id IS NOT NULL;
