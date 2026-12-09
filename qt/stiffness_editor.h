#pragma once

#include "mohr-frame/src/bridge.rs.h"

#include <QDialog>
#include <QVector>

class QSpinBox;
class QTableWidget;

// Three focused editors share the same project properties and assignment API.
class StiffnessEditor final : public QDialog {
public:
  enum class Mode { Stiffness, Thermal, Assignments };

  StiffnessEditor(mohr::Document &document, Mode mode, QWidget *parent = nullptr);

protected:
  void accept() override;

private:
  void addStiffnessRow(const mohr::StiffnessPresetDto &preset);
  void addThermalRow(const mohr::PropertyDto &preset);
  void setCount(int count);
  void refreshEffective(int row);

  mohr::Document &document_;
  Mode mode_;
  QTableWidget *table_ = nullptr;
  QSpinBox *count_ = nullptr;
  QVector<int> originalStiffnessIds_;
};
