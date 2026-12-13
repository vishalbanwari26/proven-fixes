## Projects

A project groups all work related to your firmware repository or setup — the codebase you run on Chiplab.
Everything Chiplab produces or ingests for that repository (artifacts, knowledge, runs, builds) belongs to a project, so work persists across sessions and is shared with everyone who has access to it.

A project is identified by a server-minted `project_id`.
Chiplab mints and owns this id; never invent one.

### Resolving the project id before any other tool

Most Chiplab tools require a `project_id`.
Resolve it once, at the start, and reuse it:

1. If there is an existing id you should have knowledge of it in your context.
2. If no id is in your context, use `list_projects` to see every project you have access to with its `project_id`, `name`, and `description`; if one matches the repository or setup you are working on, use it.
3. Otherwise use `create_project` to create a new project and store the returned id in `AGENTS.md` or similar for future sessions.

### Updating a project's metadata

A project carries a `name` and a `description`, both surfaced by `list_projects`.
Use `update_project` with the `project_id` to change them; the id itself never changes.
Only the fields you pass are updated — omit `name` or `description` to leave it as it is.

### Deleting a project

Use `delete_project` with a `project_id` to permanently delete a project.
This affects everyone with access, so only delete when sure it is no longer needed, and drop any stored copy of the id afterwards.

### Notes

- Get `project_id` from `create_project`, or recover it with `list_projects`; do not make one up.
- Commit the stored id so the whole team shares the same project.
- Access is gated by permission on the project, not by knowledge of the id.
