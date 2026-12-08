from PyInstaller.utils.hooks import collect_data_files

datas = collect_data_files("archspec")

# archspec opens cpu/../json relative to __file__, so cpu must exist on disk.
module_collection_mode = {"archspec.cpu": "pyz+py"}
