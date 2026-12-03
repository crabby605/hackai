ALTER TABLE user_feedback ADD COLUMN annotation_label TEXT
    CHECK (annotation_label IN ('debugging', 'guided', 'delegated', 'reading', 'exploring'));
