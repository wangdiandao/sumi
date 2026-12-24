# Data Recovery and Version Control

## Draft backups

While you edit, Sumi backs up the content of every open document shortly after each change and at least every 10 minutes. The backups live in the `draftsRecover` folder of Sumi's user data folder (on Windows `%APPDATA%\Sumi\draftsRecover`).

- If Sumi did not close properly, it offers to recover the unsaved documents at the next launch. Recovered documents open as unsaved documents and never overwrite the original files.
- When you close a document with "Don't Save", its backup is kept; open the drafts folder to find it again.

## Saving safely

Sumi saves through a temporary file and replaces the original only when the write succeeded, so a failed save never leaves a half-written file. When another program changes an open file, Sumi asks before reloading it.

## Version control

For a full history, keep your documents in a version control system such as Git, or in a folder synchronized by a service that keeps file versions. Plain Markdown files work well with both.
