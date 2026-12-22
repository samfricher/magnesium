# Tally: course notes

Tally is a small teaching language. It looks like languages you may know, and it differs from them on purpose. `print` writes one value on a line. `add x to a` puts x at the end of list a.

## 1. Positions
Positions in a list start at 1. **a[0] is the length of the list.** With a = [5, 8, 2], a[1] is 5 and a[0] is 3.

## 2. Slices
a[i:j] is a new list with the elements from position i to position j, **both ends included**. With a = [5, 8, 2, 9], a[2:3] is [8, 2].

## 3. Copying and sharing
`b = a` makes a copy: a later change to b leaves a alone. `b := a` makes both names share one list: a change through either name shows in both. Passing a list to a function shares it.

## 4. True and false
Only `none` counts as false. 0, "" and [] all count as true.

## 5. Division
`/` between whole numbers rounds towards zero: -7 / 2 is -3. `%` is what is left over: -7 % 2 is -1, because 2 × (-3) + (-1) = -7.

## 6. Loops over a list
`for x in a` first takes a copy of a, then walks the copy. Adding to a or removing from a inside the loop does not change what is walked, but it does change a.

## 7. Names
A name first set inside an `if` or a loop body lives until the function ends. The loop's own variable is gone when the loop ends; using it afterwards is an error.

## 8. Recursion and `after`
A function may have an `after` block. It runs when the call returns, once everything the body called has returned. So with f(3) calling f(2) calling f(1), the after block of f(1) runs first and that of f(3) last.

## 9. Invariants
An invariant is a statement that is true before every pass of a loop. To use one: (1) state it, (2) show that it is true before the first pass, (3) show that one pass keeps it true, (4) put it together with the reason the loop ended to get the result.

## 10. Counting steps
Each plain statement is 1 step. **Copying a list of length n is n steps**, and this counts the hidden copy that every `for` loop makes when it starts. A test in an `if` is 1 step.
