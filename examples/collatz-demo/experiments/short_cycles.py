"""Exact enumeration of cycles of the shortcut Collatz map with T^k(n) = n and k <= K.

If T^k(n) = n then n * (2^k - 3^o) = c, where o and c are determined by the parity vector.
Every parity vector of length k is tried, so the enumeration is exhaustive. Integers only.
"""
import itertools, json, sys

def T(n):
    return n // 2 if n % 2 == 0 else (3 * n + 1) // 2

K = int(sys.argv[1]) if len(sys.argv) > 1 else 16
cycles, vectors = set(), 0
for k in range(1, K + 1):
    for v in itertools.product((0, 1), repeat=k):
        vectors += 1
        o = c = 0
        for j, odd in enumerate(v):
            if odd:
                c = 3 * c + 2**j
                o += 1
        d = 2**k - 3**o
        if d > 0 and c % d == 0 and c // d > 0:
            n = x = c // d
            orbit = []
            for _ in range(k):
                orbit.append(x)
                x = T(x)
            if x == n:
                cycles.add(tuple(sorted(set(orbit))))
json.dump({"max_length": K, "parity_vectors_checked": vectors, "cycles": sorted(cycles)},
          open("experiments/short_cycles.json", "w"), indent=2)
print(f"k <= {K}: {vectors} parity vectors, cycles found: {sorted(cycles)}")
