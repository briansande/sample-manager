# A Pack prefix comes from its Pack-group's own name alone

Card names never change once Uploaded (ADR 0001), so whatever rule makes a Pack prefix is written onto the Card for good. We work each prefix out from the Pack-group's own name only, never by comparing it with other Packs, so a Pack always gets the same prefix however the Library grows. The obvious alternative, giving each Pack the shortest prefix no other Pack has, makes neater names but would change an existing Pack's prefix whenever a similar Pack is added, leaving the same Pack on the Card under two prefixes.

## Consequences

- A Pack added later could, in principle, get the same prefix as an existing one. We accept this: file names still never collide (the numeric suffix sees to that), and the rule can be revised if it happens. A test pins the real Library's Pack-group names so a rule change can't reintroduce a clash among them.
