const two = (value: number) => String(value).padStart(2, "0");

/** 360 → 06:00 */
export const clock = (seconds: number) => `${two(Math.floor(seconds / 60))}:${two(seconds % 60)}`;

/** 3070 → 3.07 GB */
export const size = (megabytes: number) =>
  megabytes < 1000 ? `${megabytes} MB` : `${Number((megabytes / 1000).toFixed(2))} GB`;
