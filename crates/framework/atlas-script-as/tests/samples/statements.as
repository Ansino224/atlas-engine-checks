// Every statement form.
void statements(int n, array<int>@ values) {
    int total = 0;
    int a, b = 2, c(3);
    if (n > 0) {
        total = 1;
    } else if (n < 0) {
        total = -1;
    } else {
        total = 0;
    }
    if (n == 1) total++;
    for (int i = 0; i < n; i++) {
        total += i;
    }
    for (int i = 0, j = n; i < j; i++, j--) {
        total += j - i;
    }
    for (;;) {
        break;
    }
    for (total = 0; total < 3;) total++;
    while (total > 100) {
        total /= 2;
        if (total == 7) continue;
    }
    do {
        total--;
    } while (total > 0);
    switch (n) {
        case 0:
            total = 10;
            break;
        case 1:
        case 2:
            total = 2;
            break;
        default:
            total = -n;
    }
    try {
        values[0] = total;
    } catch {
        total = 0;
    }
    {
        int scoped = 1;
        total += scoped;
    }
    ;
    return;
}

int early(bool flag) {
    if (!flag) return 0;
    else return 1;
}
