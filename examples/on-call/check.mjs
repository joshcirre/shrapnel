import {shouldPage} from './alerts.mjs';

export function check() {
  return [4, 5, 6].map(errors => ({
    errors,
    expected: errors >= 5,
    actual: shouldPage(errors),
  }));
}

if (typeof process !== 'undefined') {
  for (const {errors, expected, actual} of check()) {
    if (actual !== expected) {
      throw new Error(errors + ' errors: expected ' + expected + ', received ' + actual);
    }
  }
}
