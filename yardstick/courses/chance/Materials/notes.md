# Chance: course notes

## 1. Conditional probability
P(A | B) = P(A and B) / P(B), when P(B) > 0. Conditioning throws away every outcome outside B and rescales what is left.

## 2. Bayes' rule
P(A | B) = P(B | A)P(A) / P(B), with P(B) = P(B | A)P(A) + P(B | not A)P(not A).

## 3. Independence
A and B are independent when P(A and B) = P(A)P(B). Events that cannot both happen, each with positive chance, are never independent.

## 4. Expected value
E(X) is the sum of x P(X = x). E(aX + bY) = aE(X) + bE(Y), always, independent or not.

## 5. Variance
Var(X) = E(X²) − E(X)². Var(aX + b) = a²Var(X). For independent X and Y, Var(X + Y) = Var(X) + Var(Y).

## 6. Successes in n trials
n independent trials, each a success with chance p: P(X = k) = C(n, k) p^k (1 − p)^(n − k).

## 7. Mean and variance of a count
Write the count as a sum of n variables that are 1 or 0. Its mean is np and its variance is np(1 − p).

## 8. Either of two events
P(A or B) = P(A) + P(B) − P(A and B).

## 9. Sample variance
**In this course the sample variance of x₁, …, xₙ divides by n**, not by n − 1 as some books do: s² = (1/n) Σ (xᵢ − mean)².

## 10. Median
Sort the values. With an odd number of them, take the middle one. **With an even number, this course takes the lower of the two middle values**, so that the median is always one of the data.
