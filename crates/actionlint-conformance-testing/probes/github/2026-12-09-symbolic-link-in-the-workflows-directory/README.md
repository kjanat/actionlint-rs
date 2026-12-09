# Symbolic link in the workflows directory

The pushed commit holds three entries:

- `.github/workflows/probe-control.yml`, a regular file.
- `.github/workflows/probe-symbolic-link.yml`, a symbolic link (mode `120000`) whose text is
  `../../workflow-sources/target-of-the-symbolic-link.yml`.
- `workflow-sources/target-of-the-symbolic-link.yml`, the regular file the link names.

`target-of-the-symbolic-link.yml` in this directory is that file. The link is stored here as its
target file: a checkout on a file system without symbolic links would turn a link into a text file.
