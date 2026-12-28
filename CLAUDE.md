# Camp Smithy

## Rules of Development

A feature isn't done when its tests pass. Run it as the user will, on data like theirs, look at
the result yourself, and ask before showing it:

1. Is everything working? Each button pressed, each state seen: empty, long, failed, slow.
2. Does it look good? Screenshots viewed, not just taken, and the UI principles
   checked on them.
3. Is anything missing? What would the user ask on seeing it: why is this empty, what changed,
   where did it go?
4. What are the consequences? What else an action touches is told before it, and can be undone.
5. Does every message have a button that does what it calls for? Always: with nothing to press
   it is made possible first, or the message isn't shown. What the message is about goes on top
   of any list, never folded away. Progress has a bar instead.
6. Is every operation and transition instant? What only changes the UI, with the data at hand
   (a checkbox, a tab, a language, going back), has no visible delay: measure it, don't guess.
   What loads for more than 0.5 s shows a loader; UI-only things never need one.

What the answers turn up is fixed first, then shipped.
