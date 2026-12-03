CREATE TABLE stats_card_referrals (
    day DATE NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('github', 'linkedin', 'discord', 'slack', 'website', 'other')),
    visits BIGINT NOT NULL DEFAULT 1,
    PRIMARY KEY (day, source)
);
