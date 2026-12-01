from caelum.config import load, save


def test_new_online_profile_and_legacy_cleanup_settings(tmp_path):
    path = tmp_path / "config.toml"
    config = load(path)
    assert config.cleanup.model == "openai/gpt-oss-20b"
    config.stt.vocabulary = "Acme, Zoë\nPostgreSQL"
    save(config, path)
    assert load(path) == config

    path.write_text('[cleanup]\nstyle = "email"\nmodel = "my-editor"\nreasoning_effort = "high"\n')
    migrated = load(path)
    assert migrated.cleanup.model == "my-editor"
    assert migrated.cleanup.reasoning_effort == "high"
    save(migrated, path)
    assert "style =" not in path.read_text()

    for old in ('[cleanup]\nstyle = "light"\nmodel = ""', '[stt]\nlanguage = "en"'):
        path.write_text(old)
        assert load(path).cleanup.model == ""


def test_retired_preview_options_are_ignored_without_execution(tmp_path):
    path = tmp_path / "config.toml"
    path.write_text('[stt]\nengine = "local"\nlocal_binary = "do-not-run"\nlocal_model_path = "/old/model.bin"\n')
    config = load(path)
    assert not hasattr(config.stt, "local_binary")
    assert config.stt.local_model == ""
