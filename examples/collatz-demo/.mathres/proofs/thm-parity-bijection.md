# Proof

**Claim.** If $n' = n + 2^k t$ then $v_k(n') = v_k(n)$ and $T^k(n') = T^k(n) + 3^{o} t$, with $o$ as in [[prop-affine-formula]].

Induct on $k$; $k=0$ is trivial. For the step, write $n' = n + 2^k(2t)$. The induction hypothesis gives $v_k(n')=v_k(n)$ and $T^k(n') = T^k(n) + 2\cdot 3^{o}t$, so the two values have the same parity. Applying $T$ adds $3^{o}t$ in the even case and $3^{o+1}t$ in the odd case.

So the map is well defined. For injectivity suppose $v_{k+1}(n)=v_{k+1}(n')$. By induction $n' = n + 2^k t$, and the claim gives $T^k(n') - T^k(n) = 3^{o}t$. Both values have the same parity, so $t$ is even and $n' \equiv n \pmod{2^{k+1}}$. Both sets have $2^k$ elements, so injectivity gives bijectivity. $\blacksquare$
