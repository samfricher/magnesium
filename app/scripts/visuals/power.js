visual({
  title: "How likely is this test to notice the difference?",
  predict: "If $n$ goes from $9$ to $36$ and nothing else changes, what happens to the power?",
  controls: {
    mu: ["True mean $\mu_1$", 0, 2, 0.8, 0.1],
    n: ["Sample size $n$", 4, 64, 9],
    alpha: ["Level $\alpha$", 0.01, 0.1, 0.05, 0.01],
  },
  draw({ mu, n, alpha }) {
    const se = 2 / Math.sqrt(n);
    const H0 = dist.normal(0, se);
    const H1 = dist.normal(mu, se);
    const c = H0.inv(1 - alpha);
    const power = 1 - H1.cdf(c);
    return [
      plot(
        { x: [-2, 4], xlabel: "sample mean $\bar x$" },
        curve(H0.pdf, "$\bar X$ if $H_0$: $\mu = 0$"),
        curve(H1.pdf, `$\bar X$ if $\mu = ${fmt(mu)}$`),
        area(H0.pdf, c, 4, `$\alpha = ${fmt(alpha)}$`),
        area(H1.pdf, c, 4, `power = ${fmt(power)}`),
        vline(c, `reject past $${fmt(c)}$`),
      ),
      `The spread of $\bar X$ is $\sigma/\sqrt{n} = 2/\sqrt{${n}} = ${fmt(se)}$.`,
    ];
  },
});
