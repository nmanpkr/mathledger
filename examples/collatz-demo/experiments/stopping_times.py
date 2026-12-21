"""Heuristic experiment: stopping times of the shortcut Collatz map. Finite checks are not a proof."""
import csv, sys

def T(n):
    return n // 2 if n % 2 == 0 else (3 * n + 1) // 2

def sigma(n, cap=10_000):
    x = n
    for k in range(1, cap + 1):
        x = T(x)
        if x < n:
            return k
    return None

N = int(sys.argv[1]) if len(sys.argv) > 1 else 20_000
record = 0
with open("experiments/records.csv", "w", newline="") as f:
    w = csv.writer(f, lineterminator="\n")
    w.writerow(["n", "stopping_time"])
    for n in range(3, N + 1):
        s = sigma(n)
        assert s is not None, n
        if s > record:
            record = s
            w.writerow([n, s])
print(f"3 <= n <= {N}: all stopping times finite, maximum {record}")
