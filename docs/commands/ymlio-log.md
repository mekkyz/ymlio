# ymlio log

Show the history of one value through git.

```text
ymlio log FILE [PATH] [OPTIONS]
ymlio log FILE:LINE[:COLUMN] [OPTIONS]
```

## Description

```text
Lists the commits that changed the value at PATH, or the values below it, the
newest one first. Commits that only sorted, indented or quoted in another way are
left out. It goes on if a key or the file had another name before, and if the
value came from another YAML file. These steps are guesses, and each one says so.

Without PATH, each value of the file is listed with its last change. A value that
was removed is not in this list. With '' as PATH, every change of the whole file
is listed.

The history is read with the program git. Nothing is changed.
```

## Examples

```sh
ymlio log compose.yml services.web.image
ymlio log compose.yml:4
ymlio log compose.yml
ymlio log compose.yml services --since '2 weeks ago' --patch
ymlio log compose.yml '' --since yesterday
```

## Flags

```text
  -n, --number <N>              Only the newest N commits, without PATH N values
      --since <TIME>            Only changes since then, such as 2026-08-01
                                or "2 weeks ago"
  -p, --patch                   Show the lines of each change
      --comments                List commits that only changed a comment too
      --format <text|json>      How to show the history
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
  -h, --help                    Show this help
```
