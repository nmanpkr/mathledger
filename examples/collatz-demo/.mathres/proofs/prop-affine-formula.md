# Proof

Induction on $k$. For $k=0$ take $c=0$. Suppose $2^k T^k(n) = 3^o n + c$ and put $x = T^k(n)$.

- If $x$ is even, $2T(x) = x$ by [[lem-even-step]], so $2^{k+1}T^{k+1}(n) = 3^o n + c$.
- If $x$ is odd, $2T(x) = 3x+1$ by [[lem-odd-step]], so
$$2^{k+1}T^{k+1}(n) = 3\cdot 2^k x + 2^k = 3^{o+1} n + (3c + 2^k).$$

In both cases the new constant depends only on the old one, $k$, and the parity of $x$. $\blacksquare$
