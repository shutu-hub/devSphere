<template>
  <div class="login-backdrop" aria-hidden="true">
    <svg viewBox="0 0 1920 1080" preserveAspectRatio="xMidYMid slice" focusable="false">
      <defs>
        <linearGradient id="authCurveLeft" x1="0%" y1="100%" x2="55%" y2="30%">
          <stop offset="0%" stop-color="#9ec4ef" stop-opacity="0.55" />
          <stop offset="55%" stop-color="#c5daf5" stop-opacity="0.28" />
          <stop offset="100%" stop-color="#e8f1fb" stop-opacity="0" />
        </linearGradient>
        <linearGradient id="authCurveRight" x1="100%" y1="0%" x2="40%" y2="70%">
          <stop offset="0%" stop-color="#a8cbf0" stop-opacity="0.5" />
          <stop offset="60%" stop-color="#d2e4f8" stop-opacity="0.22" />
          <stop offset="100%" stop-color="#f5f8fd" stop-opacity="0" />
        </linearGradient>
        <pattern id="authDots" width="28" height="28" patternUnits="userSpaceOnUse">
          <circle cx="2" cy="2" r="1.1" fill="#9eb6d4" fill-opacity="0.28" />
        </pattern>
      </defs>
      <path
        d="M-40 1180 C 220 820, 380 980, 620 760 C 860 540, 980 700, 1200 520 L 1200 1180 Z"
        fill="url(#authCurveLeft)"
        stroke="#b7cfe9"
        stroke-opacity="0.35"
        stroke-width="1.2"
      />
      <path
        d="M980 -40 C 1180 180, 1320 40, 1520 220 C 1720 400, 1780 180, 2020 280 L 2020 -40 Z"
        fill="url(#authCurveRight)"
        stroke="#b7cfe9"
        stroke-opacity="0.32"
        stroke-width="1.2"
      />
      <rect x="0" y="0" width="900" height="520" fill="url(#authDots)" opacity="0.55" />
      <rect x="1080" y="560" width="840" height="520" fill="url(#authDots)" opacity="0.4" />
    </svg>
  </div>
</template>
